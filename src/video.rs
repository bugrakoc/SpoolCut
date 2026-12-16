// SPDX-License-Identifier: GPL-3.0-only
//! Verify codec declarations before changing a video-only timing grid.
//!
//! Inspect the supported AVC/HEVC header and access-unit envelope, then test
//! candidate level/tier limits against planned or muxed packet timing. Only
//! decoder configuration declarations may change; coded pictures are copied.
//! This is not a full codec conformance decoder: unchanged picture syntax,
//! entropy data and reference-picture validity rely on the source encoder.
use crate::{
    iso::{self, Atom},
    media::{self, Index, Packet},
    plan::{Plan, ticks_us},
    process::{self, Result},
    timing::Time,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{File, OpenOptions},
    io::{Seek, SeekFrom, Write},
    path::Path,
    sync::atomic::AtomicBool,
    time::Duration,
};

/// Encoded level identifier and HEVC tier, not a decimal display value.
/// AVC has no tier; its high_tier flag must remain false.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize,
)]
pub(crate) struct Declaration {
    level: u8,
    high_tier: bool,
}

impl Declaration {
    pub fn label(self, avc: bool) -> String {
        if avc {
            format!("H.264 Level {}.{}", self.level / 10, self.level % 10)
        } else {
            let tier = if self.high_tier { "High" } else { "Main" };
            format!(
                "HEVC Level {}.{} {tier} Tier",
                self.level / 30,
                self.level % 30 / 3
            )
        }
    }
}

/// Verified header properties and per-packet slice counts used by the
/// retiming budget checks. Dimensions describe the coded picture before crop.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub(crate) struct Video {
    pub avc: bool,
    pub declaration: Declaration,
    profile: u8,
    width: i64,
    height: i64,
    buffer: i64,
    reorder: i64,
    pps: u32,
    depth: u8,
    base_profile: bool,
    ctb: i64,
    rows: i64,
    columns: i64,
    slices: Vec<i64>,
}

// Named integer syntax elements extracted from trace_headers diagnostics.
type Fields = BTreeMap<String, i64>;

/// Requires a bounded, nonnegative syntax value, with an explicit default
/// only where the caller permits omission.
fn field(fields: &Fields, name: &str, default: Option<i64>) -> Result<i64> {
    fields
        .get(name)
        .copied()
        .or(default)
        .filter(|value| (0..=i64::from(i32::MAX)).contains(value))
        .ok_or_else(|| format!("Missing or invalid codec parameter {name}"))
}

fn require(condition: bool, message: &str) -> Result<()> {
    if condition {
        Ok(())
    } else {
        Err(message.into())
    }
}

/// Extracts one set of relevant parameter-set fields through FFmpeg's
/// bitstream filters without decoding pictures. Rejects unsupported timing
/// and SEI signaling rather than assuming it survives a rate change.
fn trace(source: &Index, path: &Path, avc: bool, cancel: &AtomicBool) -> Result<[Fields; 3]> {
    let mut command = media::ffmpeg();
    command.args(["-v", "info", "-nostats"]);
    media::input(&mut command, path)?;
    // Inspect parameter sets and SEI; omit picture payloads from the trace.
    let types = if avc { "6|7|8|13|15" } else { "32-34|39|40" };
    command.args([
        "-map",
        &format!("0:{}", source.video.index),
        "-c",
        "copy",
        "-bsf:v",
        &format!("filter_units=pass_types={types},trace_headers"),
        "-f",
        "null",
        "-",
    ]);
    let output = process::diagnostics(command, cancel, Duration::from_secs(300), 16_000_000)?;
    // Fixed slots: VPS (HEVC only), SPS, PPS. Multiple instances cannot
    // establish the single-configuration envelope used by the rewriter.
    let mut sets: [Fields; 3] = Default::default();
    let mut current = None;
    let mut sections = [false; 3];
    let mut extended_sei = false;
    let mut unsupported_sei = false;
    for line in String::from_utf8_lossy(&output).lines() {
        let Some(line) = line
            .strip_prefix("[trace_headers @ ")
            .and_then(|line| line.split_once("] "))
            .map(|(_, line)| line.trim())
        else {
            continue;
        };
        let section = match line {
            "Video Parameter Set" => Some(0usize),
            "Sequence Parameter Set" => Some(1),
            "Picture Parameter Set" => Some(2),
            _ => None,
        };
        if let Some(section) = section {
            require(
                !sections[section],
                "Conflicting or multiple video parameter sets",
            )?;
            sections[section] = true;
            current = Some(section);
            continue;
        }
        let mut words = line.split_ascii_whitespace();
        let (Some(position), Some(name), Some(_bits), Some("="), Some(value)) = (
            words.next(),
            words.next(),
            words.next(),
            words.next(),
            words.next(),
        ) else {
            current = None;
            continue;
        };
        if position.parse::<usize>().is_err() {
            continue;
        }
        let value = value
            .parse::<i64>()
            .map_err(|_| "Invalid codec parameter in header trace")?;
        // Only user_data_unregistered (SEI payload type 5) is accepted here;
        // an extended payload type cannot be treated as that single byte.
        if name == "last_payload_type_byte" {
            unsupported_sei |= extended_sei || value != 5;
        }
        if matches!(name, "ff_byte" | "last_payload_size_byte") {
            extended_sei = name == "ff_byte";
        }
        if let Some(section) = current {
            sets[section].insert(name.into(), value);
        }
    }
    require(
        !sets[1].is_empty() && !sets[2].is_empty() && (avc || !sets[0].is_empty()),
        "Unable to verify the video parameter sets with trace_headers",
    )?;
    // A new container clock cannot override fixed codec cadence or HRD
    // promises without changing more of the bitstream than is supported.
    for set in &sets {
        for (key, value) in set {
            let fixed = matches!(
                key.as_str(),
                "fixed_frame_rate_flag"
                    | "pic_struct_present_flag"
                    | "frame_field_info_present_flag"
                    | "field_seq_flag"
                    | "general_interlaced_source_flag"
                    | "vps_num_hrd_parameters"
            ) || key.ends_with("hrd_parameters_present_flag")
                || key.ends_with("poc_proportional_to_timing_flag");
            require(
                *value == 0 || !fixed,
                "video-only retiming requires progressive video without fixed codec timing or HRD",
            )?;
        }
        for prefix in ["", "vui_", "vps_"] {
            if let Some(scale) = set.get(&format!("{prefix}time_scale")) {
                require(
                    *scale > 0
                        && set
                            .get(&format!("{prefix}num_units_in_tick"))
                            .is_some_and(|value| *value > 0),
                    "Invalid codec clock in video parameter sets",
                )?;
            }
        }
    }
    require(
        !unsupported_sei,
        "video-only editing does not support this SEI metadata",
    )?;
    Ok(sets)
}

/// Validates the supported progressive AVC profiles and extracts coded
/// macroblock dimensions, reference/reorder limits and the active PPS ID.
fn avc_headers(sps: &Fields, pps: &Fields) -> Result<Video> {
    let s = |name| field(sps, name, None);
    let p = |name| field(pps, name, None);
    let sn = |name, default| field(sps, name, Some(default));
    let profile = s("profile_idc")?;
    let level = s("level_idc")?;
    let depth = sn("bit_depth_luma_minus8", 0)?;
    require(
        matches!(profile, 66 | 77 | 100 | 110),
        "AVC profile is outside the verified retiming envelope",
    )?;
    require(
        level != 9 && !(level == 11 && profile < 100 && s("constraint_set3_flag")? != 0),
        "AVC Level 1b is outside the verified retiming envelope",
    )?;
    require(
        s("frame_mbs_only_flag")? == 1
            && sn("chroma_format_idc", 1)? == 1
            && depth <= if profile == 110 { 2 } else { 0 }
            && depth == sn("bit_depth_chroma_minus8", 0)?
            && p("num_slice_groups_minus1")? == 0
            && p("redundant_pic_cnt_present_flag")? == 0
            && (level < 30 || profile == 66 || s("direct_8x8_inference_flag")? == 1)
            && s("seq_parameter_set_id")? == p("seq_parameter_set_id")?,
        "Retiming requires progressive AVC 4:2:0 without redundant pictures or slice groups",
    )?;
    // When explicit VUI restrictions are absent, use a conservative
    // upper bound rather than guessing the encoder's actual DPB usage.
    let buffer = sn("max_dec_frame_buffering", 16)?;
    let reorder = sn("max_num_reorder_frames", buffer)?;
    require(
        buffer >= s("max_num_ref_frames")? && reorder <= buffer && buffer <= 16,
        "Invalid AVC decoded picture buffer",
    )?;
    // Level limits use uncropped macroblock dimensions, not display size.
    let width = 16 * (s("pic_width_in_mbs_minus1")? + 1);
    let height = 16 * (s("pic_height_in_map_units_minus1")? + 1);
    let crop_x = 2 * (sn("frame_crop_left_offset", 0)? + sn("frame_crop_right_offset", 0)?);
    let crop_y = 2 * (sn("frame_crop_top_offset", 0)? + sn("frame_crop_bottom_offset", 0)?);
    require(
        width <= 65535 && height <= 65535 && width > crop_x && height > crop_y,
        "Invalid AVC coded dimensions or crop",
    )?;
    Ok(Video {
        avc: true,
        declaration: Declaration {
            level: level.try_into().map_err(|_| "Invalid AVC level")?,
            high_tier: false,
        },
        profile: profile as u8,
        width,
        height,
        buffer,
        reorder,
        pps: p("pic_parameter_set_id")? as u32,
        depth: depth as u8,
        base_profile: s("constraint_set0_flag")? != 0
            || s("constraint_set1_flag")? != 0
            || s("constraint_set2_flag")? != 0,
        ctb: 0,
        rows: 1,
        columns: 1,
        slices: Vec::new(),
    })
}

/// Validates the supported progressive, single-layer HEVC Main/Main 10
/// configuration and extracts its DPB, coding-tree and tile constraints.
fn hevc_headers(vps: &Fields, sps: &Fields, pps: &Fields) -> Result<Video> {
    let v = |name| field(vps, name, None);
    let s = |name| field(sps, name, None);
    let p = |name| field(pps, name, None);
    let sn = |name, default| field(sps, name, Some(default));
    for set in [vps, sps, pps] {
        require(
            field(set, "nuh_layer_id", None)? == 0
                && field(set, "nuh_temporal_id_plus1", None)? == 1,
            "HEVC parameter sets must belong to the base layer",
        )?;
    }
    for key in [
        "vps_max_layers_minus1",
        "vps_max_layer_id",
        "vps_num_layer_sets_minus1",
        "vps_max_sub_layers_minus1",
        "vps_extension_flag",
    ] {
        require(
            v(key)? == 0,
            "HEVC extensions and multiple layers are outside the verified retiming envelope",
        )?;
    }
    require(
        s("sps_max_sub_layers_minus1")? == 0
            && s("sps_extension_present_flag")? == 0
            && p("pps_extension_present_flag")? == 0
            && v("vps_video_parameter_set_id")? == s("sps_video_parameter_set_id")?
            && s("sps_seq_parameter_set_id")? == p("pps_seq_parameter_set_id")?,
        "Unsupported HEVC extensions or conflicting parameter-set identifiers",
    )?;
    let profile = s("general_profile_idc")?;
    let level = s("general_level_idc")?;
    let high_tier = s("general_tier_flag")? == 1;
    let depth = s("bit_depth_luma_minus8")?;
    require(
        matches!(profile, 1 | 2)
            && s("general_profile_space")? == 0
            && sn("general_one_picture_only_constraint_flag", 0)? == 0
            && s("chroma_format_idc")? == 1
            && depth <= if profile == 2 { 2 } else { 0 }
            && depth == s("bit_depth_chroma_minus8")?
            && (s("general_progressive_source_flag")? == 1
                || s("general_frame_only_constraint_flag")? == 1
                || sn("field_seq_flag", 1)? == 0),
        "Retiming requires progressive HEVC Main or Main 10 4:2:0",
    )?;
    // Both VPS and SPS declare decoder limits; SPS requirements must fit
    // inside the corresponding VPS limits for the only supported sublayer.
    let buffer = v("vps_max_dec_pic_buffering_minus1[0]")? + 1;
    let sps_buffer = s("sps_max_dec_pic_buffering_minus1[0]")? + 1;
    let reorder = s("sps_max_num_reorder_pics[0]")?;
    let vps_reorder = v("vps_max_num_reorder_pics[0]")?;
    require(
        buffer <= 16
            && vps_reorder < buffer
            && sps_buffer <= buffer
            && reorder < sps_buffer
            && reorder <= vps_reorder,
        "Invalid HEVC decoded picture buffer",
    )?;
    let width = s("pic_width_in_luma_samples")?;
    let height = s("pic_height_in_luma_samples")?;
    let crop_x = 2 * (sn("conf_win_left_offset", 0)? + sn("conf_win_right_offset", 0)?);
    let crop_y = 2 * (sn("conf_win_top_offset", 0)? + sn("conf_win_bottom_offset", 0)?);
    let ctb = 3
        + s("log2_min_luma_coding_block_size_minus3")?
        + s("log2_diff_max_min_luma_coding_block_size")?;
    let rows = 1 + field(pps, "num_tile_rows_minus1", Some(0))?;
    let columns = 1 + field(pps, "num_tile_columns_minus1", Some(0))?;
    require(
        width <= 65535
            && height <= 65535
            && width > crop_x
            && height > crop_y
            && (4..=6).contains(&ctb)
            && rows <= 22
            && columns <= 20,
        "Invalid HEVC dimensions, coding tree block or tile configuration",
    )?;
    Ok(Video {
        avc: false,
        declaration: Declaration {
            level: level.try_into().map_err(|_| "Invalid HEVC level")?,
            high_tier,
        },
        profile: profile as u8,
        width,
        height,
        buffer,
        reorder,
        pps: p("pps_pic_parameter_set_id")? as u32,
        depth: depth as u8,
        base_profile: s("general_profile_compatibility_flag[1]")? == 1,
        ctb,
        rows,
        columns,
        slices: Vec::new(),
    })
}

/// Builds the verified metadata needed for retiming, including a dry-run
/// configuration rewrite and an access-unit framing walk of every packet.
pub(crate) fn inspect(source: &Index, path: &Path, cancel: &AtomicBool) -> Result<Video> {
    let avc = source.info.codec == "h264";
    let [vps, sps, pps] = trace(source, path, avc, cancel)?;
    let mut header = if avc {
        avc_headers(&sps, &pps)?
    } else {
        hevc_headers(&vps, &sps, &pps)?
    };
    let config = source.video.configuration()?;
    // An identity rewrite still validates the supported configuration
    // layout and matching declarations before accepting retiming metadata.
    rewrite(&config, &header, header.declaration)?;
    require(
        source
            .video
            .field("field_order")
            .as_str()
            .is_none_or(|order| matches!(order, "unknown" | "progressive")),
        "container declares field-coded video",
    )?;
    header.slices = picture_slices(source, &header, &config, path, cancel)?;
    Ok(header)
}

/// Removes valid emulation-prevention bytes from a NAL payload, rejecting
/// invalid escape sequences before interpreting header bits.
fn rbsp(escaped: &[u8]) -> Result<Vec<u8>> {
    let mut result = Vec::with_capacity(escaped.len());
    let mut zeros = 0;
    for (i, &byte) in escaped.iter().enumerate() {
        if zeros == 2 && byte <= 3 {
            require(
                byte == 3 && escaped.get(i + 1).is_some_and(|&next| next <= 3),
                "Invalid parameter-set emulation prevention",
            )?;
            zeros = 0;
            continue;
        }
        result.push(byte);
        zeros = if byte == 0 { zeros + 1 } else { 0 };
    }
    Ok(result)
}

/// Reinstates emulation prevention when rebuilding a modified NAL payload.
fn escape(raw: &[u8]) -> Vec<u8> {
    let mut result = Vec::with_capacity(raw.len());
    let mut zeros = 0;
    for &byte in raw {
        if zeros == 2 && byte <= 3 {
            result.push(3);
            zeros = 0;
        }
        result.push(byte);
        zeros = if byte == 0 { zeros + 1 } else { 0 };
    }
    result
}

fn byte(bytes: &[u8], offset: usize) -> Result<u8> {
    bytes
        .get(offset)
        .copied()
        .ok_or_else(|| "Truncated video decoder configuration".into())
}

fn word(bytes: &[u8], offset: usize) -> Result<usize> {
    Ok(usize::from(u16::from_be_bytes([
        byte(bytes, offset)?,
        byte(bytes, offset + 1)?,
    ])))
}

/// Produces a configuration record with a nondecreasing level/tier.
/// Changes only the permitted level/tier bits in the record and parameter
/// sets; the escaped NAL lengths must stay unchanged for in-place staging.
fn rewrite(config: &[u8], header: &Video, output: Declaration) -> Result<Vec<u8>> {
    let input = header.declaration;
    require(
        output.level >= input.level
            && (!input.high_tier || output.high_tier)
            && (!header.avc || !output.high_tier),
        "Invalid codec declaration change",
    )?;
    // avcC and hvcC carry their level identifiers at different offsets.
    // The container declarations must agree with the traced parameter sets.
    let level_offset = if header.avc { 3 } else { 12 };
    let tier = u8::from(output.high_tier) << 5;
    require(
        byte(config, 0)? == 1
            && byte(config, level_offset)? == input.level
            && byte(config, 1)? == (header.profile | u8::from(input.high_tier) << 5),
        "container profile, tier or level conflicts with video parameter sets",
    )?;
    let mut data = config.to_vec();
    let mut rewrite_nal = |offset: usize, size: usize, kind: u8| -> Result<()> {
        let skip = if header.avc { 1 } else { 2 };
        let start = offset + skip;
        let end = offset + size;
        let bytes = config
            .get(start..end)
            .ok_or("Truncated codec parameter set")?;
        // Edit RBSP bytes rather than escaped offsets: prevention bytes
        // can shift the position of subsequent syntax fields.
        let mut raw = rbsp(bytes)?;
        if header.avc {
            require(
                raw.get(..3) == config.get(1..4),
                "AVC SPS conflicts with the container profile or level",
            )?;
            raw[2] = output.level;
        } else {
            let ptl = if kind == 32 { 4 } else { 1 };
            require(
                raw.get(ptl..ptl + 12) == config.get(1..13),
                "HEVC VPS/SPS profile, tier or level conflicts with the container",
            )?;
            raw[ptl] = (raw[ptl] & !32) | tier;
            raw[ptl + 11] = output.level;
        }
        // Re-escaping can change NAL length even when only a few bits change.
        // Reject that case instead of shifting sample-entry box boundaries.
        let escaped = escape(&raw);
        require(
            escaped.len() == bytes.len(),
            "Parameter-set rewrite requires a different NAL length",
        )?;
        data[start..end].copy_from_slice(&escaped);
        Ok(())
    };
    if header.avc {
        let length = word(config, 6)?;
        require(
            byte(config, 5)? & 31 == 1
                && length > 0
                && byte(config, 8)? & 31 == 7
                && byte(config, 8 + length)? == 1,
            "Retiming requires one AVC SPS and PPS",
        )?;
        let pps = 9 + length;
        let pps_size = word(config, pps)?;
        let extension = config
            .get(pps + 2 + pps_size..)
            .ok_or("Truncated AVC PPS")?;
        require(
            pps_size > 0 && byte(config, pps + 2)? & 31 == 8,
            "Invalid AVC PPS",
        )?;
        require(
            extension.is_empty()
                || (extension.len() == 4
                    && extension[0] & 3 == 1
                    && extension[1] & 7 == header.depth
                    && extension[2] & 7 == header.depth
                    && extension[3] == 0),
            "AVC extension conflicts with the SPS",
        )?;
        rewrite_nal(8, length, 7)?;
    } else {
        require(
            word(config, 19)? == 0
                && byte(config, 16)? & 3 == 1
                && byte(config, 17)? & 7 == header.depth
                && byte(config, 18)? & 7 == header.depth
                && (byte(config, 21)? >> 3) & 7 <= 1,
            "HEVC decoder configuration conflicts with the SPS or declares a fixed FPS",
        )?;
        let mut offset = 23;
        let mut sets = BTreeSet::new();
        for _ in 0..byte(config, 22)? {
            let kind = byte(config, offset)? & 63;
            let count = word(config, offset + 1)?;
            offset += 3;
            if (32..=34).contains(&kind) {
                require(
                    count == 1 && sets.insert(kind),
                    "Retiming requires one HEVC VPS, SPS and PPS",
                )?;
            }
            for _ in 0..count {
                let size = word(config, offset)?;
                offset += 2;
                require(
                    size >= 2
                        && config.get(offset..offset + size).is_some()
                        && byte(config, offset)? >> 1 == kind,
                    "Invalid HEVC decoder configuration NAL",
                )?;
                if matches!(kind, 32 | 33) {
                    rewrite_nal(offset, size, kind)?;
                }
                offset += size;
            }
        }
        require(
            offset == config.len() && sets.len() == 3,
            "Incomplete HEVC decoder configuration",
        )?;
        data[1] = (config[1] & !32) | tier;
    }
    data[level_offset] = output.level;
    Ok(data)
}

/// Counts and validates picture slices per indexed video packet in decode
/// order. Matroska is demuxed to a temporary byte stream for payload access.
fn picture_slices(
    source: &Index,
    header: &Video,
    config: &[u8],
    path: &Path,
    cancel: &AtomicBool,
) -> Result<Vec<i64>> {
    let matroska = process::media_format(path)? == "matroska";
    // Matroska packet file offsets do not directly address an isolated
    // length-prefixed payload. Use stream-copy demuxing, not decoding.
    let temp = if matroska {
        let dir = tempfile::tempdir().map_err(|error| error.to_string())?;
        let all = dir.path().join("video-packets.bin");
        let mut command = media::ffmpeg();
        media::input(&mut command, path)?;
        command
            .args([
                "-map",
                &format!("0:{}", source.video.index),
                "-c",
                "copy",
                "-f",
                "data",
            ])
            .arg(&all);
        media::execute(command, cancel, 4096)?;
        Some((dir, all))
    } else {
        None
    };
    let mut file = File::open(temp.as_ref().map_or(path, |(_, path)| path.as_path()))
        .map_err(|error| error.to_string())?;
    let file_size = file.metadata().map_err(|error| error.to_string())?.len();
    // The decoder configuration specifies the width of each NAL size prefix.
    let length = usize::from(byte(config, if header.avc { 4 } else { 21 })? & 3) + 1;
    let mut slices = Vec::with_capacity(source.video_packets.len());
    let mut offset = 0;
    for packet in &source.video_packets {
        media::check_cancel(cancel)?;
        if !matroska {
            offset = packet
                .pos
                .as_deref()
                .and_then(|value| value.parse::<u64>().ok())
                .ok_or("Missing video packet offset")?;
        }
        let end = offset
            .checked_add(packet.bytes()? as u64)
            .filter(|&end| end <= file_size)
            .ok_or("Invalid video packet bounds")?;
        slices.push(slices_in_packet(&mut file, offset, end, length, header)?);
        offset = end;
    }
    require(
        !matroska || offset == file_size,
        "Demuxed Matroska video packet sizes changed",
    )?;
    Ok(slices)
}

/// Walks one length-prefixed packet and verifies a single ordered access
/// unit referencing the available PPS. Rejects unsupported NAL types and
/// HEVC layer/temporal IDs, including in-band parameter sets.
fn slices_in_packet(
    file: &mut File,
    mut offset: u64,
    end: u64,
    length: usize,
    header: &Video,
) -> Result<i64> {
    let header_size = if header.avc { 1 } else { 2 };
    let mut slices = 0;
    let mut last_mb = None;
    while offset < end {
        let prefix_size = length + header_size + 1;
        require(
            end - offset >= prefix_size as u64,
            "Truncated video NAL prefix",
        )?;
        let mut prefix = [0u8; 7];
        iso::read(file, offset, &mut prefix[..prefix_size])?;
        let size = prefix[..length]
            .iter()
            .fold(0u64, |size, byte| (size << 8) | u64::from(*byte));
        let nal = offset + length as u64;
        let first = prefix[length];
        require(
            size > header_size as u64 && size <= end - nal && first & 128 == 0,
            "Invalid video NAL framing",
        )?;
        let kind = if header.avc {
            first & 31
        } else {
            (first >> 1) & 63
        };
        let picture = if header.avc {
            require(
                matches!(kind, 1 | 5 | 6 | 9 | 12),
                "Unsupported AVC NAL type while verifying retiming",
            )?;
            matches!(kind, 1 | 5)
        } else {
            require(
                matches!(kind, 0..=9 | 16..=21 | 35 | 38..=40)
                    && first & 1 == 0
                    && prefix[length + 1] == 1,
                "Unsupported HEVC NAL type, layer or temporal identifier while verifying retiming",
            )?;
            kind < 32
        };
        if picture {
            let payload_size = size - header_size as u64;
            // Only the initial slice-header fields are needed. Avoid
            // copying the full compressed picture into memory.
            let count = payload_size.min(32) as usize;
            let mut data = [0u8; 32];
            iso::read(file, nal + header_size as u64, &mut data[..count])?;
            let mut escaped = &data[..count];
            // A bounded prefix may end at an escape byte whose following
            // byte is outside the prefix; do not treat that as a full NAL.
            if payload_size > count as u64 && escaped.ends_with(&[0, 0, 3]) {
                escaped = &escaped[..count - 1];
            }
            let raw = rbsp(escaped)?;
            require(
                (byte(&raw, 0)? & 128 != 0) == (slices == 0),
                "Video packet must contain one ordered access unit",
            )?;
            // AVC starts with first_mb_in_slice and slice_type; HEVC starts
            // with a first-slice flag plus an extra bit for IRAP pictures.
            // Advance to the PPS ID according to that syntax.
            let mut bit = if header.avc {
                let mut bit = 0;
                let mb = golomb(&raw, &mut bit)?;
                require(
                    last_mb.is_none_or(|previous| previous < mb)
                        && i64::from(mb) < (header.width / 16) * (header.height / 16),
                    "AVC slices are not in macroblock order",
                )?;
                last_mb = Some(mb);
                let kind = golomb(&raw, &mut bit)?;
                require(kind <= 9 && kind % 5 <= 2, "Unsupported AVC slice type")?;
                bit
            } else if (16..=21).contains(&kind) {
                2
            } else {
                1
            };
            require(
                golomb(&raw, &mut bit)? == header.pps,
                "Slice refers to an unavailable parameter set",
            )?;
            slices += 1;
        }
        offset = nal + size;
    }
    require(slices > 0, "Video packet contains no coded picture")?;
    Ok(slices)
}

/// Reads an unsigned Exp-Golomb field from a bounded slice-header prefix.
fn golomb(data: &[u8], bit: &mut usize) -> Result<u32> {
    let mut next = || {
        let value = byte(data, *bit / 8).map(|byte| (byte >> (7 - *bit % 8)) & 1);
        *bit += 1;
        value
    };
    let mut zeros = 0;
    while next()? == 0 {
        zeros += 1;
        require(zeros < 24, "Oversized slice header Exp-Golomb value")?;
    }
    let mut value = 1;
    for _ in 0..zeros {
        value = value * 2 + u32::from(next()?);
    }
    Ok(value - 1)
}

/// Tests whether decoder configurations match after raising both verified
/// declarations to their common minimum. Without both verified headers,
/// compare the original configurations instead.
pub(crate) fn common_configuration(
    a: &media::Details,
    b: &media::Details,
    codec: &str,
) -> Result<bool> {
    let a_config = a.video.configuration()?;
    let b_config = b.video.configuration()?;
    let (Some(a_video), Some(b_video)) = (&a.header, &b.header) else {
        return media::configuration_matches(codec, &a_config, &b_config);
    };
    let target = Declaration {
        level: a_video.declaration.level.max(b_video.declaration.level),
        high_tier: a_video.declaration.high_tier || b_video.declaration.high_tier,
    };
    let a_config = rewrite(&a_config, a_video, target)?;
    let b_config = rewrite(&b_config, b_video, target)?;
    media::configuration_matches(codec, &a_config, &b_config)
}

/// Computes the expected decoder record without modifying a media file.
pub(crate) fn target_config(source: &Index, target: Option<Declaration>) -> Result<Vec<u8>> {
    let config = source.video.configuration()?;
    if let Some(declaration) = target {
        return rewrite(
            &config,
            source
                .video_header
                .as_ref()
                .ok_or("Missing verified video headers")?,
            declaration,
        );
    }
    Ok(config)
}

/// Patches only the staged ISO file's avcC/hvcC record after verifying its
/// size and source configuration. Callers must never pass original media.
pub(crate) fn patch(path: &Path, source: &Index, target: Declaration) -> Result<()> {
    let header = source
        .video_header
        .as_ref()
        .ok_or("Missing verified video headers")?;
    if target == header.declaration {
        return Ok(());
    }
    let mut file = OpenOptions::new()
        .read(true)
        .write(true)
        .open(path)
        .map_err(|error| error.to_string())?;
    let mut atom = Atom::root(&file)?;
    for name in [b"moov", b"trak", b"mdia", b"minf", b"stbl", b"stsd"] {
        atom = atom.child(&mut file, name)?;
    }
    // Skip the sample-description full-box fields and the fixed visual
    // sample-entry prefix before locating the decoder configuration box.
    atom = atom
        .skip(8)?
        .child(&mut file, if header.avc { b"avc1" } else { b"hvc1" })?
        .skip(78)?
        .child(&mut file, if header.avc { b"avcC" } else { b"hvcC" })?;
    let original = source.video.configuration()?;
    require(
        atom.end - atom.payload == original.len() as u64,
        "Staged decoder configuration changed size",
    )?;
    let mut staged = vec![0; original.len()];
    iso::read(&mut file, atom.payload, &mut staged)?;
    require(
        media::configuration_matches(&source.info.codec, &original, &staged)?,
        "Staged decoder configuration differs from source",
    )?;
    let rewritten = rewrite(&staged, header, target)?;
    require(
        media::configuration_matches(
            &source.info.codec,
            &target_config(source, Some(target))?,
            &rewritten,
        )?,
        "Staged codec declaration differs from the plan",
    )?;
    file.seek(SeekFrom::Start(atom.payload))
        .and_then(|_| file.write_all(&rewritten))
        .and_then(|_| file.flush())
        .map_err(|error| error.to_string())
}

// Table columns match the destructuring in check_avc and check_hevc.
// Use the Annex A coded-size, rate, buffer and processing limits, not the
// display resolution or nominal frame rate alone.
type AvcLevel = (u8, i64, i64, i64, i64, i64, i64, i64);
type HevcLevel = (u8, i64, i64, i64, i64, i64, i64, i64, i64, i64);

// H.264 Annex A, Tables A-1, A-2 and A-4. Level 1b is excluded.
const AVC_LEVELS: &[AvcLevel] = &[
    (10, 99, 1485, 396, 64, 175, 2, 0),
    (11, 396, 3000, 900, 192, 500, 2, 0),
    (12, 396, 6000, 2376, 384, 1000, 2, 0),
    (13, 396, 11880, 2376, 768, 2000, 2, 0),
    (20, 396, 11880, 2376, 2000, 2000, 2, 0),
    (21, 792, 19800, 4752, 4000, 4000, 2, 0),
    (22, 1620, 20250, 8100, 4000, 4000, 2, 0),
    (30, 1620, 40500, 8100, 10000, 10000, 2, 22),
    (31, 3600, 108000, 18000, 14000, 14000, 4, 60),
    (32, 5120, 216000, 20480, 20000, 20000, 4, 60),
    (40, 8192, 245760, 32768, 20000, 25000, 4, 60),
    (41, 8192, 245760, 32768, 50000, 62500, 2, 24),
    (42, 8704, 522240, 34816, 50000, 62500, 2, 24),
    (50, 22080, 589824, 110400, 135000, 135000, 2, 24),
    (51, 36864, 983040, 184320, 240000, 240000, 2, 24),
    (52, 36864, 2073600, 184320, 240000, 240000, 2, 24),
    (60, 139264, 4177920, 696320, 240000, 240000, 2, 24),
    (61, 139264, 8355840, 696320, 480000, 480000, 2, 24),
    (62, 139264, 16711680, 696320, 800000, 800000, 2, 24),
];

// H.265 Annex A, Tables A.8–A.10, profiles Main and Main 10.
const HEVC_LEVELS: &[HevcLevel] = &[
    (30, 36864, 552960, 128, 0, 350, 2, 16, 1, 1),
    (60, 122880, 3686400, 1500, 0, 1500, 2, 16, 1, 1),
    (63, 245760, 7372800, 3000, 0, 3000, 2, 20, 1, 1),
    (90, 552960, 16588800, 6000, 0, 6000, 2, 30, 2, 2),
    (93, 983040, 33177600, 10000, 0, 10000, 2, 40, 3, 3),
    (120, 2228224, 66846720, 12000, 30000, 12000, 4, 75, 5, 5),
    (123, 2228224, 133693440, 20000, 50000, 20000, 4, 75, 5, 5),
    (
        150, 8912896, 267386880, 25000, 100000, 25000, 6, 200, 11, 10,
    ),
    (
        153, 8912896, 534773760, 40000, 160000, 40000, 8, 200, 11, 10,
    ),
    (
        156, 8912896, 1069547520, 60000, 240000, 60000, 8, 200, 11, 10,
    ),
    (
        180, 35651584, 1069547520, 60000, 240000, 60000, 8, 600, 22, 20,
    ),
    (
        183, 35651584, 2139095040, 120000, 480000, 120000, 8, 600, 22, 20,
    ),
    (
        186, 35651584, 4278190080, 240000, 800000, 240000, 8, 600, 22, 20,
    ),
];

/// One retained compressed picture with microsecond clocks and payload cost.
struct AccessUnit {
    decode_us: i128,
    presentation_us: i128,
    bytes: i128,
    slices: i128,
}

/// Timeline-wide demand, including joins; minimum gaps capture peak timing
/// pressure independently of the average bitrate and nominal frame rate.
struct Load {
    packets: Vec<AccessUnit>,
    cfr_240: bool,
    decode_gap: i128,
    presentation_gap: i128,
    duration: i128,
    bytes: i128,
}

/// Actual muxed packet clock used in post-export verification.
struct OutputClock<'a> {
    packets: &'a [&'a Packet],
    base: Time,
    matroska: bool,
}

/// Builds the complete retained access-unit schedule from planned cuts and
/// optional muxed timestamps. Uses source packet bytes and slice counts.
fn load(
    plan: &Plan,
    duration: i64,
    output: Option<OutputClock<'_>>,
    cancel: &AtomicBool,
) -> Result<Load> {
    let duration = i128::from(duration);
    let mut load = Load {
        packets: Vec::new(),
        cfr_240: plan
            .clips
            .iter()
            .all(|clip| clip.grid == Some(Time::integer(240))),
        decode_gap: duration,
        presentation_gap: duration,
        duration,
        bytes: 0,
    };
    for clip in &plan.clips {
        let source = &plan.sources[&clip.clip.source];
        let info = source
            .video_header
            .as_ref()
            .ok_or("Missing verified video metadata")?;
        let mut presentation = Vec::with_capacity(clip.video.len());
        for (ordinal, i) in clip.video.clone().enumerate() {
            media::check_cancel(cancel)?;
            let packet = &source.video_packets[i];
            let bytes = packet.bytes()? as i128;
            let decode_us = i128::from(clip.start) + i128::from(clip.decode(source, ordinal)?);
            let presentation_us = i128::from(clip.start)
                + i128::from(clip.presentation(source, packet.pts.unwrap())?);
            presentation.push((presentation_us, ordinal));
            let (decode_us, presentation_us) = if let Some(clock) = &output {
                let actual = clock
                    .packets
                    .get(load.packets.len())
                    .ok_or("Missing verified output video packet")?;
                // Matroska does not provide the same explicit decode clock
                // as ISO media. Retain planned DTS while checking actual PTS.
                let decode = if clock.matroska {
                    decode_us
                } else {
                    i128::from(ticks_us(
                        clock.base,
                        actual.dts.ok_or("Missing output DTS")?,
                    )?)
                };
                (
                    decode,
                    i128::from(ticks_us(
                        clock.base,
                        actual.pts.ok_or("Missing output PTS")?,
                    )?),
                )
            } else {
                (decode_us, presentation_us)
            };
            load.packets.push(AccessUnit {
                decode_us,
                presentation_us,
                bytes,
                slices: i128::from(info.slices[i]),
            });
            load.bytes += bytes;
        }
        // Compare presentation rank with decode rank within each clip to
        // bound reordering against the declared decoder configuration.
        presentation.sort_unstable();
        require(
            presentation
                .iter()
                .enumerate()
                .all(|(i, &(_, decode))| decode.saturating_sub(i) as i64 <= info.reorder),
            "Picture reordering exceeds the declared decoder configuration",
        )?;
    }
    // Include inter-clip gaps, not just the cadence within each source.
    for pair in load.packets.windows(2) {
        load.decode_gap = load.decode_gap.min(pair[1].decode_us - pair[0].decode_us);
    }
    let mut points: Vec<_> = load
        .packets
        .iter()
        .map(|packet| packet.presentation_us)
        .collect();
    points.sort_unstable();
    for pair in points.windows(2) {
        load.presentation_gap = load.presentation_gap.min(pair[1] - pair[0]);
    }
    require(
        load.decode_gap > 0 && load.presentation_gap > 0,
        "Retimed pictures collide on the decode or presentation clock",
    )?;
    Ok(load)
}

/// Codec-specific limits normalized into integer work, bit and time units
/// for the shared access-unit budget checks.
struct Budget {
    work_per_picture: i128,
    work_per_second: i128,
    picture_limit: i128,
    bits_per_second: i128,
    buffer_bits: i128,
    max_slices: i128,
    slice_numerator: i128,
    slice_denominator: i128,
    hevc: bool,
    tiles: i128,
    tiles_per_second: i128,
    compression_numerator: i128,
    compression_denominator: i128,
    max_picture_rate: i128,
}

/// For the 240 fps CFR grid, a full millisecond subtracted from 4166 µs
/// suggests a physically impossible 3166 µs interval on Matroska's ms clock.
/// After reserving the ISO staging margin, rounding both endpoints to ticks
/// leaves at least floor(gap / tick) ticks. Apply this only to planned
/// intervals. Verification still checks actual PTS and planned Matroska DTS.
fn matroska_grid_gap(gap: i128) -> i128 {
    (gap - 40).div_euclid(1000) * 1000
}

/// Checks sustained bitrate, peak picture throughput, coded-picture buffer,
/// compression and slice/tile processing limits for a candidate declaration.
fn check_budget(load: &Load, budget: &Budget, clock: i128, cancel: &AtomicBool) -> Result<()> {
    const SECOND: i128 = 1_000_000;
    // Allow for output-clock quantization conservatively by reducing the
    // available decode interval. Presentation allowance is applied by caller.
    let shortest = if load.cfr_240 && clock == 1000 {
        matroska_grid_gap(load.decode_gap).min(load.presentation_gap)
    } else {
        (load.decode_gap - clock).min(load.presentation_gap)
    };
    require(
        shortest > 0
            && shortest * budget.max_picture_rate >= SECOND
            && shortest * budget.work_per_second >= budget.work_per_picture * SECOND,
        "Picture-processing throughput exceeds the declared level",
    )?;
    require(
        load.bytes * 8 * SECOND <= budget.bits_per_second * load.duration,
        "Sustained bitrate exceeds the declared level or tier",
    )?;
    // Model a buffer drained at the candidate bit rate between decode times,
    // then filled by the next complete packet. Count full packet bytes as
    // a conservative upper bound on coded picture payload demand.
    let mut queued = 0;
    let mut previous = 0;
    for (i, unit) in load.packets.iter().enumerate() {
        media::check_cancel(cancel)?;
        let interval = if i == 0 { 0 } else { unit.decode_us - previous };
        let gap = interval - clock;
        queued = (queued - interval * budget.bits_per_second).max(0) + unit.bytes * 8 * SECOND;
        require(
            queued + clock * budget.bits_per_second <= budget.buffer_bits * SECOND,
            "Access unit exceeds the coded picture buffer",
        )?;
        // The first picture has no preceding decode interval; derive its
        // available budget from picture size and the level's picture rate.
        let work = if i == 0 {
            (budget.work_per_picture * SECOND)
                .max(budget.work_per_second * SECOND / budget.max_picture_rate)
        } else {
            budget.work_per_second * gap
        };
        require(
            budget.compression_numerator == 0
                || unit.bytes * SECOND * budget.compression_denominator
                    <= work * budget.compression_numerator,
            "Access unit exceeds the level's maximum bytes per access unit",
        )?;
        let slice_work = if i == 0 && budget.hevc {
            budget.work_per_picture * SECOND
        } else {
            work
        };
        require(
            unit.slices <= budget.max_slices
                && (budget.slice_denominator == 0
                    || (budget.hevc && unit.slices == 1)
                    || unit.slices * budget.slice_denominator * SECOND
                        <= budget.slice_numerator * slice_work),
            "Access unit exceeds the slice processing limit",
        )?;
        if budget.tiles > 1 {
            let tile_work = if i == 0 {
                budget.tiles_per_second / 120 * budget.work_per_picture * SECOND
            } else {
                budget.tiles_per_second * gap * budget.picture_limit
            };
            require(
                budget.tiles * budget.picture_limit * SECOND <= tile_work,
                "Access unit exceeds the tile processing limit",
            )?;
        }
        previous = unit.decode_us;
    }
    Ok(())
}

/// Applies AVC Annex A macroblock, DPB and profile-dependent limits before
/// evaluating the shared packet budget.
fn check_avc(
    header: &Video,
    limit: AvcLevel,
    minimum: u8,
    load: &Load,
    clock: i128,
    cancel: &AtomicBool,
) -> Result<()> {
    let (level, frame_mbs, mbs_per_second, dpb, bit_rate, cpb, min_cr, slices) = limit;
    let (width, height) = (header.width / 16, header.height / 16);
    let picture = width * height;
    require(
        picture <= frame_mbs && width * width <= 8 * frame_mbs && height * height <= 8 * frame_mbs,
        "Coded macroblock dimensions exceed the level's frame size limits",
    )?;
    require(
        picture * header.buffer <= dpb,
        "Declared AVC decoded picture buffer exceeds the level",
    )?;
    // Some upward level transitions tighten constraints that cannot be
    // established without deeper coded macroblock analysis.
    require(
        !((minimum < 30 && level >= 30) || (minimum == 30 && level >= 31)),
        "Promotion would tighten AVC motion-vector or bi-prediction constraints",
    )?;
    require(
        !(header.profile == 110 && level < 60 && picture > 1620 && picture > frame_mbs / 4),
        "AVC High 10 macroblocks per slice cannot be established from headers",
    )?;
    // Convert the table's bitrate and CPB entries using profile factors.
    let factor = if header.base_profile {
        1000
    } else {
        match header.profile {
            110 => 3000,
            100 => 1250,
            _ => 1000,
        }
    };
    let budget = Budget {
        work_per_picture: picture.into(),
        work_per_second: mbs_per_second.into(),
        picture_limit: frame_mbs.into(),
        bits_per_second: i128::from(bit_rate) * factor,
        buffer_bits: i128::from(cpb) * factor,
        max_slices: picture.into(),
        slice_numerator: 1,
        slice_denominator: if header.profile == 66 {
            0
        } else {
            slices.into()
        },
        hevc: false,
        tiles: 1,
        tiles_per_second: 0,
        compression_numerator: if header.profile == 100 { 384 } else { 0 },
        compression_denominator: min_cr.into(),
        max_picture_rate: if level >= 60 { 300 } else { 172 },
    };
    check_budget(load, &budget, clock, cancel)
}

/// Applies HEVC Annex A luma-sample, CTB, DPB and tile limits before
/// evaluating the tier-specific packet budget.
fn check_hevc(
    header: &Video,
    limit: HevcLevel,
    high: bool,
    load: &Load,
    clock: i128,
    cancel: &AtomicBool,
) -> Result<()> {
    let (
        level,
        luma,
        luma_per_second,
        main_rate,
        high_rate,
        main_cpb,
        min_cr,
        slices,
        rows,
        columns,
    ) = limit;
    let (width, height) = (header.width, header.height);
    let picture = width * height;
    require(
        picture <= luma && width * width <= 8 * luma && height * height <= 8 * luma,
        "Coded luma dimensions exceed the level's picture size limits",
    )?;
    require(
        level < 150 || header.ctb >= 5,
        "HEVC levels 5 and above require 32- or 64-sample coding tree blocks",
    )?;
    // Smaller pictures relative to MaxLumaPs permit more DPB pictures.
    let buffer = if picture * 4 <= luma {
        16
    } else if picture * 2 <= luma {
        12
    } else if picture * 4 <= 3 * luma {
        8
    } else {
        6
    };
    require(
        header.buffer <= buffer && header.rows <= rows && header.columns <= columns,
        "Declared HEVC decoded picture buffer or tile grid exceeds the level",
    )?;
    let budget = Budget {
        work_per_picture: picture.into(),
        work_per_second: luma_per_second.into(),
        picture_limit: luma.into(),
        bits_per_second: i128::from(if high { high_rate } else { main_rate }) * 1000,
        buffer_bits: i128::from(if high { high_rate } else { main_cpb }) * 1000,
        max_slices: slices.into(),
        slice_numerator: slices.into(),
        slice_denominator: luma.into(),
        hevc: true,
        tiles: i128::from(header.rows * header.columns),
        tiles_per_second: i128::from(120 * rows * columns),
        compression_numerator: if header.profile == 1 || header.base_profile {
            12
        } else {
            15
        },
        compression_denominator: if high { 32 } else { 8 * i128::from(min_cr) },
        max_picture_rate: 300,
    };
    check_budget(load, &budget, clock, cancel)
}

/// Selects the first sufficient nondecreasing level/tier for the full plan.
/// Returns None when neither retiming nor declaration harmonization is needed.
pub(crate) fn select_declaration(
    plan: &Plan,
    clock: i64,
    cancel: &AtomicBool,
) -> Result<Option<Declaration>> {
    let first = &plan.sources[&plan.clips[0].clip.source];
    let changing_speed = plan.clips.iter().any(|clip| clip.speed != Time::ONE);
    let mut input_declarations = plan
        .sources
        .values()
        .filter_map(|source| source.video_header.as_ref().map(|info| info.declaration));
    let first_declaration = input_declarations.next();
    if !changing_speed
        && input_declarations.all(|declaration| Some(declaration) == first_declaration)
    {
        return Ok(None);
    }
    // Lowest input level bounds AVC transitions; highest input level and
    // tier are the floor for every output candidate.
    let mut lowest = u8::MAX;
    let mut highest = 0;
    let mut high = false;
    for source in plan.sources.values() {
        let header = source.video_header.as_ref().ok_or_else(|| {
            source
                .retime_problem
                .clone()
                .unwrap_or_else(|| "Missing verified video metadata".into())
        })?;
        let input = header.declaration;
        let known = if header.avc {
            AVC_LEVELS.iter().any(|level| level.0 == input.level)
        } else {
            HEVC_LEVELS
                .iter()
                .any(|level| level.0 == input.level && (!input.high_tier || level.4 > 0))
        };
        require(known, "Unknown declared codec level or tier")?;
        lowest = lowest.min(input.level);
        highest = highest.max(input.level);
        high |= input.high_tier;
    }
    let header = first
        .video_header
        .as_ref()
        .ok_or("Missing verified video metadata")?;
    let mut load = load(plan, plan.duration, None, cancel)?;
    let clock = i128::from(clock);
    // Reserve clock-quantization margin before testing candidate limits.
    load.presentation_gap = if load.cfr_240 && clock == 1000 {
        matroska_grid_gap(load.presentation_gap)
    } else {
        load.presentation_gap - clock
    };
    load.duration -= clock;
    let mut first_error = None;
    let mut last_error = None;
    // A passing budget is not enough: every source's configuration must
    // also admit the same supported declaration rewrite.
    let mut candidate =
        |declaration: Declaration, check: Result<()>| -> Result<Option<Declaration>> {
            media::check_cancel(cancel)?;
            let check = check.and_then(|()| {
                for source in plan.sources.values() {
                    target_config(source, Some(declaration))?;
                }
                Ok(())
            });
            if let Err(error) = check {
                let message = format!("{}: {error}", declaration.label(header.avc));
                first_error.get_or_insert_with(|| message.clone());
                last_error = Some(message);
                Ok(None)
            } else {
                Ok(Some(declaration))
            }
        };
    // Try levels in ascending order, preferring Main Tier at each HEVC
    // level unless a source already requires High Tier.
    if header.avc {
        for &level in AVC_LEVELS.iter().filter(|level| level.0 >= highest) {
            let declaration = Declaration {
                level: level.0,
                high_tier: false,
            };
            if let Some(output) = candidate(
                declaration,
                check_avc(header, level, lowest, &load, clock, cancel),
            )? {
                return Ok(Some(output));
            }
        }
    } else {
        for &level in HEVC_LEVELS.iter().filter(|level| level.0 >= highest) {
            for high_tier in [false, true] {
                if (!high_tier && high) || (high_tier && level.4 == 0) {
                    continue;
                }
                let declaration = Declaration {
                    level: level.0,
                    high_tier,
                };
                if let Some(output) = candidate(
                    declaration,
                    check_hevc(header, level, high_tier, &load, clock, cancel),
                )? {
                    return Ok(Some(output));
                }
            }
        }
    }
    let detail = first_error.unwrap_or_default();
    let ending = last_error
        .filter(|error| error != &detail)
        .map(|error| format!(". Highest candidate: {error}"))
        .unwrap_or_default();
    Err(format!(
        "no sufficiently verified codec level or tier. {detail}{ending}"
    ))
}

/// Rechecks the chosen declaration against actual muxed presentation timing
/// and explicit decode timing where available. Does not certify unchanged
/// picture syntax or replace the export module's packet identity checks.
pub(crate) fn verify_output(
    plan: &Plan,
    packets: &[&Packet],
    base: Time,
    matroska: bool,
    duration: i64,
    cancel: &AtomicBool,
) -> Result<()> {
    let Some(declaration) = plan.declaration else {
        return Ok(());
    };
    let first = &plan.sources[&plan.clips[0].clip.source];
    let header = first
        .video_header
        .as_ref()
        .ok_or("Missing verified video metadata")?;
    let minimum = plan
        .sources
        .values()
        .filter_map(|source| {
            source
                .video_header
                .as_ref()
                .map(|info| info.declaration.level)
        })
        .min()
        .ok_or("Missing verified codec levels")?;
    let load = load(
        plan,
        duration,
        Some(OutputClock {
            packets,
            base,
            matroska,
        }),
        cancel,
    )?;
    let clock = if matroska { 1000 } else { 0 };
    let verified = if header.avc {
        let limit = *AVC_LEVELS
            .iter()
            .find(|limit| limit.0 == declaration.level)
            .ok_or("Unknown output AVC level")?;
        check_avc(header, limit, minimum, &load, clock, cancel)
    } else {
        let limit = *HEVC_LEVELS
            .iter()
            .find(|limit| limit.0 == declaration.level)
            .ok_or("Unknown output HEVC level")?;
        check_hevc(header, limit, declaration.high_tier, &load, clock, cancel)
    };
    verified.map_err(|error| {
        format!(
            "Output exceeds the planned {} limits: {error}",
            declaration.label(header.avc)
        )
    })
}
