// SPDX-License-Identifier: GPL-3.0-only
#include "detail.h"

#include <QMap>
#include <QRegularExpression>
#include <QTemporaryDir>

#include <algorithm>
#include <limits>

using namespace Qt::StringLiterals;

namespace spoolcut::detail {
namespace {

using Fields = QMap<QString, qint64>;

int byteAt(QByteArrayView data, qsizetype offset)
{
    require(offset >= 0 && offset < data.size(), u"incomplete video decoder configuration or NAL unit"_s);
    return static_cast<unsigned char>(data[offset]);
}

quint32 unsignedAt(QByteArrayView data, qsizetype offset, int count)
{
    quint32 value = 0;
    for (int i = 0; i < count; ++i)
        value = (value << 8) | static_cast<quint32>(byteAt(data, offset + i));
    return value;
}

struct ParameterSets {
    Fields sps;
    Fields pps;
    Fields vps;
};

int field(const Fields &fields, const QString &name, int inferred = -1)
{
    const auto value = fields.value(name, inferred);
    require(value >= 0 && value <= std::numeric_limits<int>::max(),
            u"missing or invalid codec parameter %1"_s.arg(name));
    return static_cast<int>(value);
}

ParameterSets traceParameterSets(const Media &media, bool avc, const Cancel &cancel)
{
    const auto types = avc ? u"6|7|8|13|15"_s : u"32-34|39|40"_s;
    const auto trace = QString::fromUtf8(runTool(u"ffmpeg"_s,
        {u"-nostdin"_s, u"-hide_banner"_s, u"-nostats"_s, u"-v"_s, u"info"_s, u"-xerror"_s,
         u"-protocol_whitelist"_s, u"file"_s, u"-f"_s, media.demuxer, u"-i"_s, mediaPath(media.path),
         u"-map"_s, u"0:%1"_s.arg(media.video.index), u"-c"_s, u"copy"_s,
         u"-bsf:v"_s, u"filter_units=pass_types=%1,trace_headers"_s.arg(types), u"-f"_s, u"null"_s, u"-"_s},
         cancel, ToolOutput::Diagnostics));

    static const QRegularExpression line(
        uR"((?:^|\n)\[trace_headers @ [^\]\r\n]+\] (?:(Video Parameter Set|Sequence Parameter Set|Picture Parameter Set|(?:Prefix |Suffix )?Supplemental Enhancement Information|Packet:)|\s*\d+\s+(\S+)\s+([01]+)\s+=\s+(-?\d+)\b))"_s);
    ParameterSets sets;
    Fields *current = nullptr;
    bool extendedSeiType = false;
    bool unsupportedSei = false;
    for (auto matches = line.globalMatch(trace); matches.hasNext();) {
        const auto entry = matches.next();
        const auto section = entry.capturedView(1);
        if (!section.isEmpty()) {
            current = section == u"Sequence Parameter Set" ? &sets.sps :
                      section == u"Picture Parameter Set" ? &sets.pps :
                      section == u"Video Parameter Set" ? &sets.vps : nullptr;
            require(!current || current->empty(), u"conflicting or multiple video parameter sets"_s);
            continue;
        }
        const auto name = entry.captured(2);
        bool ok = false;
        const auto value = entry.capturedView(4).toLongLong(&ok);
        require(ok, u"invalid codec parameter in header trace"_s);
        if (name == u"last_payload_type_byte"_s)
            unsupportedSei |= extendedSeiType || value != 5;
        if (name == u"ff_byte"_s || name == u"last_payload_size_byte"_s)
            extendedSeiType = name == u"ff_byte"_s;
        if (current)
            current->insert(name, value);
    }
    require(!sets.sps.empty() && !sets.pps.empty() && (avc || !sets.vps.empty()),
            u"unable to verify the video parameter sets with trace_headers"_s);
    static const QRegularExpression timing(
        uR"((?:fixed_frame_rate_flag|.*hrd_parameters_present_flag|.*poc_proportional_to_timing_flag|pic_struct_present_flag|frame_field_info_present_flag|field_seq_flag|general_interlaced_source_flag|vps_num_hrd_parameters))"_s);
    for (const auto *set : {&sets.vps, &sets.sps, &sets.pps}) {
        for (auto it = set->cbegin(); it != set->cend(); ++it) {
            require(it.value() == 0 || !timing.match(it.key()).hasMatch(),
                    u"video-only retiming requires progressive video without fixed codec timing or HRD"_s);
        }
        for (const auto &prefix : {u""_s, u"vui_"_s, u"vps_"_s}) {
            const auto scale = prefix + u"time_scale"_s;
            if (set->contains(scale))
                require(set->value(scale) > 0 && set->value(prefix + u"num_units_in_tick"_s) > 0,
                        u"invalid codec clock in video parameter sets"_s);
        }
    }
    require(!unsupportedSei, u"video-only editing does not support this SEI metadata"_s);
    return sets;
}

VideoHeaders avcHeaders(const ParameterSets &sets)
{
    const auto &sps = sets.sps;
    const auto &pps = sets.pps;
    const auto profile = field(sps, u"profile_idc"_s);
    const auto level = field(sps, u"level_idc"_s);
    require(profile == 66 || profile == 77 || profile == 100 || profile == 110,
            u"AVC profile is outside the verified retiming envelope"_s);
    require(level != 9 && !(level == 11 && profile < 100 && field(sps, u"constraint_set3_flag"_s) != 0),
            u"AVC Level 1b signaling is outside the verified retiming envelope"_s);
    require(field(sps, u"frame_mbs_only_flag"_s) == 1 &&
                field(sps, u"chroma_format_idc"_s, 1) == 1 &&
                field(sps, u"bit_depth_luma_minus8"_s, 0) <= (profile == 110 ? 2 : 0) &&
                field(sps, u"bit_depth_luma_minus8"_s, 0) == field(sps, u"bit_depth_chroma_minus8"_s, 0) &&
                field(pps, u"num_slice_groups_minus1"_s) == 0 &&
                field(pps, u"redundant_pic_cnt_present_flag"_s) == 0 &&
                (level < 30 || profile == 66 || field(sps, u"direct_8x8_inference_flag"_s) == 1),
            u"retiming requires verified progressive AVC 4:2:0 without redundant pictures or slice groups"_s);
    require(field(sps, u"seq_parameter_set_id"_s) == field(pps, u"seq_parameter_set_id"_s),
            u"conflicting AVC SPS and PPS identifiers"_s);
    const auto references = field(sps, u"max_num_ref_frames"_s);
    const auto buffering = field(sps, u"max_dec_frame_buffering"_s, 16);
    const auto reorder = field(sps, u"max_num_reorder_frames"_s, buffering);
    require(buffering >= references && reorder <= buffering && buffering <= 16,
            u"invalid AVC decoded picture buffer or reordering declaration"_s);
    const auto width = checkedTicks((Wide{field(sps, u"pic_width_in_mbs_minus1"_s)} + 1) * 16,
                                    u"invalid AVC picture width"_s);
    const auto height = checkedTicks((Wide{field(sps, u"pic_height_in_map_units_minus1"_s)} + 1) * 16,
                                     u"invalid AVC picture height"_s);
    const auto displayWidth = width - 2LL * (qint64{field(sps, u"frame_crop_left_offset"_s, 0)} +
                                                     field(sps, u"frame_crop_right_offset"_s, 0));
    const auto displayHeight = height - 2LL * (qint64{field(sps, u"frame_crop_top_offset"_s, 0)} +
                                                       field(sps, u"frame_crop_bottom_offset"_s, 0));
    require(width <= 65535 && height <= 65535 && displayWidth > 0 && displayHeight > 0,
            u"invalid AVC coded dimensions or crop"_s);
    return {true, profile, {level, false}, static_cast<int>(width), static_cast<int>(height),
            static_cast<int>(displayWidth), static_cast<int>(displayHeight), buffering, reorder,
            field(pps, u"pic_parameter_set_id"_s), field(sps, u"bit_depth_luma_minus8"_s, 0),
            field(sps, u"constraint_set0_flag"_s) != 0 || field(sps, u"constraint_set1_flag"_s) != 0 ||
                field(sps, u"constraint_set2_flag"_s) != 0};
}

VideoHeaders hevcHeaders(const ParameterSets &sets)
{
    const auto &sps = sets.sps;
    const auto &pps = sets.pps;
    const auto &vps = sets.vps;
    for (const auto *set : {&vps, &sps, &pps}) {
        require(field(*set, u"nuh_layer_id"_s) == 0 && field(*set, u"nuh_temporal_id_plus1"_s) == 1,
                u"HEVC parameter sets must belong to the base layer"_s);
    }
    require(field(vps, u"vps_max_layers_minus1"_s) == 0 && field(vps, u"vps_max_layer_id"_s) == 0 &&
                field(vps, u"vps_num_layer_sets_minus1"_s) == 0 &&
                field(vps, u"vps_max_sub_layers_minus1"_s) == 0 && field(sps, u"sps_max_sub_layers_minus1"_s) == 0 &&
                field(vps, u"vps_extension_flag"_s) == 0 && field(sps, u"sps_extension_present_flag"_s) == 0 &&
                field(pps, u"pps_extension_present_flag"_s) == 0,
            u"HEVC extensions and multiple temporal or spatial layers are outside the verified retiming envelope"_s);
    require(field(vps, u"vps_video_parameter_set_id"_s) == field(sps, u"sps_video_parameter_set_id"_s) &&
                field(sps, u"sps_seq_parameter_set_id"_s) == field(pps, u"pps_seq_parameter_set_id"_s),
            u"conflicting HEVC VPS, SPS or PPS identifiers"_s);
    const auto profile = field(sps, u"general_profile_idc"_s);
    const auto level = field(sps, u"general_level_idc"_s);
    const bool highTier = field(sps, u"general_tier_flag"_s) == 1;
    require((profile == 1 || profile == 2) && field(sps, u"general_profile_space"_s) == 0 &&
                field(sps, u"general_one_picture_only_constraint_flag"_s, 0) == 0 &&
                field(sps, u"chroma_format_idc"_s) == 1 &&
                field(sps, u"bit_depth_luma_minus8"_s) <= (profile == 2 ? 2 : 0) &&
                field(sps, u"bit_depth_luma_minus8"_s) == field(sps, u"bit_depth_chroma_minus8"_s) &&
                (field(sps, u"general_progressive_source_flag"_s) == 1 ||
                 field(sps, u"general_frame_only_constraint_flag"_s) == 1 ||
                 field(sps, u"field_seq_flag"_s, 1) == 0),
            u"retiming requires verified HEVC Main or Main 10 progressive 4:2:0 video"_s);
    const auto buffering = qint64{field(sps, u"sps_max_dec_pic_buffering_minus1[0]"_s)} + 1;
    const auto reorder = field(sps, u"sps_max_num_reorder_pics[0]"_s);
    const auto vpsBuffering = qint64{field(vps, u"vps_max_dec_pic_buffering_minus1[0]"_s)} + 1;
    require(vpsBuffering <= 16 && field(vps, u"vps_max_num_reorder_pics[0]"_s) < vpsBuffering &&
                buffering <= 16 && reorder < buffering &&
                buffering <= vpsBuffering &&
                reorder <= field(vps, u"vps_max_num_reorder_pics[0]"_s),
            u"conflicting or invalid HEVC decoded picture buffer or reordering declaration"_s);
    const auto width = field(sps, u"pic_width_in_luma_samples"_s);
    const auto height = field(sps, u"pic_height_in_luma_samples"_s);
    const auto displayWidth = width - 2LL * (qint64{field(sps, u"conf_win_left_offset"_s, 0)} +
                                                  field(sps, u"conf_win_right_offset"_s, 0));
    const auto displayHeight = height - 2LL * (qint64{field(sps, u"conf_win_top_offset"_s, 0)} +
                                                    field(sps, u"conf_win_bottom_offset"_s, 0));
    require(width <= 65535 && height <= 65535 && displayWidth > 0 && displayHeight > 0,
            u"invalid HEVC coded dimensions or conformance window"_s);
    const auto ctbLog2 = 3LL + field(sps, u"log2_min_luma_coding_block_size_minus3"_s) +
                               field(sps, u"log2_diff_max_min_luma_coding_block_size"_s);
    const auto tileRows = 1LL + field(pps, u"num_tile_rows_minus1"_s, 0);
    const auto tileColumns = 1LL + field(pps, u"num_tile_columns_minus1"_s, 0);
    require(ctbLog2 >= 4 && ctbLog2 <= 6 && tileRows <= 22 && tileColumns <= 20,
            u"invalid HEVC coding tree block or tile configuration"_s);
    return {false, profile, {level, highTier}, width, height, static_cast<int>(displayWidth),
            static_cast<int>(displayHeight), static_cast<int>(vpsBuffering), reorder,
            field(pps, u"pps_pic_parameter_set_id"_s), field(sps, u"bit_depth_luma_minus8"_s),
            field(sps, u"general_profile_compatibility_flag[1]"_s) == 1, static_cast<int>(ctbLog2),
            static_cast<int>(tileRows), static_cast<int>(tileColumns)};
}

QByteArray rbsp(QByteArrayView ebsp)
{
    QByteArray result;
    result.reserve(ebsp.size());
    int zeros = 0;
    for (qsizetype i = 0; i < ebsp.size(); ++i) {
        const auto byte = byteAt(ebsp, i);
        if (zeros == 2 && byte <= 3) {
            require(byte == 3 && i + 1 < ebsp.size() && byteAt(ebsp, i + 1) <= 3,
                    u"invalid parameter-set emulation prevention"_s);
            zeros = 0;
            continue;
        }
        result.append(ebsp[i]);
        zeros = byte == 0 ? zeros + 1 : 0;
    }
    return result;
}

QByteArray ebsp(QByteArrayView raw)
{
    QByteArray result;
    int zeros = 0;
    for (const auto byte : raw) {
        if (zeros == 2 && static_cast<unsigned char>(byte) <= 3) {
            result.append('\x03');
            zeros = 0;
        }
        result.append(byte);
        zeros = byte == 0 ? zeros + 1 : 0;
    }
    return result;
}

QByteArray rewrittenConfiguration(QByteArray data, const VideoHeaders &headers, CodecLimits target)
{
    const auto declared = headers.declared;
    require(target.level >= declared.level && target.level <= 255 &&
                (!declared.highTier || target.highTier) && (!headers.avc || !target.highTier),
            u"invalid codec declaration change"_s);
    const auto tier = static_cast<int>(target.highTier) << 5;
    const qsizetype levelOffset = headers.avc ? 3 : 12;
    require(byteAt(data, 0) == 1 && byteAt(data, levelOffset) == declared.level,
            u"container level conflicts with video parameter sets"_s);
    const auto profile = byteAt(data, 1);
    require(headers.avc ? profile == headers.profile :
                profile == (headers.profile | (static_cast<int>(declared.highTier) << 5)),
            u"container profile or tier conflicts with video parameter sets"_s);

    auto rewriteNal = [&](qsizetype offset, qsizetype size, int type) {
        const int headerBytes = headers.avc ? 1 : 2;
        require(size > headerBytes, u"truncated codec parameter set"_s);
        auto raw = rbsp(QByteArrayView(data).sliced(offset + headerBytes, size - headerBytes));
        if (headers.avc) {
            require(QByteArrayView(raw).first(std::min(raw.size(), qsizetype{3})) ==
                        QByteArrayView(data).sliced(1, 3), u"AVC SPS conflicts with avcC profile or level"_s);
            raw[2] = static_cast<char>(target.level);
        } else {
            // A single-layer VPS has a 32-bit prefix before profile_tier_level.
            // The SPS has an 8-bit prefix. The general PTL is 12 bytes in both.
            const qsizetype ptl = type == 32 ? 4 : 1;
            require(raw.size() >= ptl + 12 && QByteArrayView(raw).sliced(ptl, 12) ==
                        QByteArrayView(data).sliced(1, 12),
                    u"HEVC VPS/SPS profile, compatibility flags, tier or level conflict with hvcC"_s);
            raw[ptl] = static_cast<char>((byteAt(raw, ptl) & ~0x20) | tier);
            raw[ptl + 11] = static_cast<char>(target.level);
        }
        const auto escaped = ebsp(raw);
        require(escaped.size() == size - headerBytes,
                u"parameter-set rewrite requires a different NAL length"_s);
        data.replace(offset + headerBytes, size - headerBytes, escaped);
    };

    if (headers.avc) {
        require((byteAt(data, 5) & 31) == 1, u"retiming requires exactly one AVC SPS"_s);
        const auto size = static_cast<qsizetype>(unsignedAt(data, 6, 2));
        require(size > 0 && data.size() > 8 + size && (byteAt(data, 8) & 31) == 7 &&
                    byteAt(data, 8 + size) == 1, u"retiming requires exactly one AVC SPS and PPS"_s);
        const auto ppsOffset = 9 + size;
        const auto ppsSize = static_cast<qsizetype>(unsignedAt(data, ppsOffset, 2));
        const auto extension = ppsOffset + 2 + ppsSize;
        require(ppsSize > 0 && extension <= data.size() && (byteAt(data, ppsOffset + 2) & 31) == 8,
                u"invalid AVC PPS in the decoder configuration"_s);
        if (extension != data.size())
            require(data.size() - extension == 4 && (byteAt(data, extension) & 3) == 1 &&
                        (byteAt(data, extension + 1) & 7) == headers.bitDepthMinus8 &&
                        (byteAt(data, extension + 2) & 7) == headers.bitDepthMinus8 &&
                        byteAt(data, extension + 3) == 0,
                    u"AVC extension chroma or bit depth conflicts with SPS"_s);
        rewriteNal(8, size, 7);
    } else {
        const auto temporalLayers = (byteAt(data, 21) >> 3) & 7;
        require(unsignedAt(data, 19, 2) == 0,
                u"HEVC hvcC declares an average codec frame rate that would need rewriting"_s);
        require((byteAt(data, 16) & 3) == 1 && (byteAt(data, 17) & 7) == headers.bitDepthMinus8 &&
                    (byteAt(data, 18) & 7) == headers.bitDepthMinus8 && temporalLayers <= 1,
                u"HEVC hvcC chroma, bit depth or temporal layers conflict with SPS"_s);
        qsizetype offset = 23;
        unsigned parameterSets = 0;
        for (int array = 0; array < byteAt(data, 22); ++array) {
            const auto type = byteAt(data, offset) & 63;
            const auto count = unsignedAt(data, offset + 1, 2);
            offset += 3;
            if (type >= 32 && type <= 34) {
                const auto flag = 1U << (type - 32);
                require(count == 1 && !(parameterSets & flag), u"retiming requires one HEVC VPS, SPS and PPS"_s);
                parameterSets |= flag;
            }
            for (quint32 i = 0; i < count; ++i) {
                const auto size = static_cast<qsizetype>(unsignedAt(data, offset, 2));
                offset += 2;
                require(size >= 2 && size <= data.size() - offset && (byteAt(data, offset) >> 1) == type,
                        u"invalid NAL array in HEVC decoder configuration"_s);
                if (type == 32 || type == 33)
                    rewriteNal(offset, size, type);
                offset += size;
            }
        }
        require(offset == data.size() && parameterSets == 7, u"incomplete HEVC decoder configuration"_s);
        data[1] = static_cast<char>((profile & ~0x20) | tier);
    }
    data[levelOffset] = static_cast<char>(target.level);
    return data;
}

int sliceUnsigned(QByteArrayView data, qsizetype &bit)
{
    const auto readBit = [&] {
        const auto value = (byteAt(data, bit / 8) >> (7 - bit % 8)) & 1;
        ++bit;
        return value;
    };
    int zeros = 0;
    while (readBit() == 0) {
        ++zeros;
        require(zeros < 24, u"oversized slice header Exp-Golomb value"_s);
    }
    int value = 1;
    for (int i = 0; i < zeros; ++i)
        value = (value << 1) | readBit();
    return value - 1;
}

std::vector<int> pictureSlices(const Media &media, const VideoHeaders &headers, QByteArrayView config, const Cancel &cancel)
{
    std::optional<QTemporaryDir> temporary;
    const bool matroska = media.demuxer == u"matroska"_s;
    QString path = media.path;
    if (matroska) {
        // A Matroska block position does not point to its first demuxed byte.
        temporary.emplace();
        require(temporary->isValid(), u"creating Matroska packet inspection directory"_s);
        path = temporary->filePath(u"video-packets.bin"_s);
        runTool(u"ffmpeg"_s, {u"-v"_s, u"error"_s, u"-nostdin"_s, u"-xerror"_s, u"-n"_s,
                             u"-protocol_whitelist"_s, u"file"_s, u"-f"_s, media.demuxer, u"-i"_s,
                             mediaPath(media.path), u"-map"_s, u"0:%1"_s.arg(media.video.index), u"-c"_s,
                             u"copy"_s, u"-f"_s, u"data"_s, mediaPath(path)}, cancel);
    }
    QFile file(path);
    require(file.open(QIODevice::ReadOnly), file.errorString());
    const bool avc = headers.avc;
    const auto lengthBytes = (byteAt(config, avc ? 4 : 21) & 3) + 1;
    std::vector<int> result;
    result.reserve(media.videoPackets.size());
    qint64 demuxedOffset = 0;
    for (const auto &packet : media.videoPackets) {
        checkCancelled(cancel);
        bool validPosition = matroska;
        bool validSize = false;
        const auto position = matroska ? demuxedOffset : packet.position.toLongLong(&validPosition);
        const auto bytes = packet.size.toLongLong(&validSize);
        require(validPosition && position >= 0 && validSize && bytes > 0 &&
                    position <= file.size() && bytes <= file.size() - position && file.seek(position),
                u"video packet does not have a verifiable payload position and size"_s);
        const auto end = position + bytes;
        int slices = 0;
        int lastMacroblock = -1;
        while (file.pos() < end) {
            const auto nalStart = file.pos() + lengthBytes;
            const auto headerBytes = avc ? 1 : 2;
            const auto prefix = file.read(lengthBytes + headerBytes + 1);
            require(prefix.size() == lengthBytes + headerBytes + 1, u"incomplete video NAL prefix"_s);
            const auto size = unsignedAt(prefix, 0, lengthBytes);
            require(size > static_cast<unsigned>(headerBytes) && size <= end - nalStart &&
                        !(byteAt(prefix, lengthBytes) & 0x80), u"invalid video NAL framing"_s);
            const auto first = byteAt(prefix, lengthBytes);
            const auto type = avc ? first & 31 : (first >> 1) & 63;
            if (avc) {
                require(type == 1 || type == 5 || type == 6 || type == 9 || type == 12,
                        u"unsupported AVC NAL type %1 while verifying retiming"_s.arg(type));
            } else {
                require((type <= 9 || (type >= 16 && type <= 21) || type == 35 || type == 38 ||
                         type == 39 || type == 40) && (first & 1) == 0 && byteAt(prefix, lengthBytes + 1) == 1,
                        u"unsupported HEVC NAL type, layer or temporal identifier while verifying retiming"_s);
            }
            if (avc ? type == 1 || type == 5 : type < 32) {
                const auto codedPrefixSize = std::min<qint64>(32, size - static_cast<unsigned>(headerBytes));
                require(file.seek(nalStart + headerBytes), u"could not read video slice header"_s);
                const auto codedPrefix = file.read(codedPrefixSize);
                // Exclude an emulation-prevention byte split by our prefix read.
                auto ebspPrefix = QByteArrayView(codedPrefix);
                if (codedPrefixSize < size - static_cast<unsigned>(headerBytes) && codedPrefix.endsWith(QByteArrayView("\0\0\3", 3)))
                    ebspPrefix.chop(1);
                const auto raw = rbsp(ebspPrefix);
                const bool firstSlice = (byteAt(raw, 0) & 0x80) != 0;
                require(firstSlice == (slices == 0), u"video packet does not contain one complete ordered access unit"_s);
                qsizetype bit = 0;
                if (avc) {
                    const auto macroblock = sliceUnsigned(raw, bit);
                    require(macroblock > lastMacroblock && macroblock < (headers.width / 16) * (headers.height / 16),
                            u"AVC slices are not in macroblock order"_s);
                    lastMacroblock = macroblock;
                    const auto sliceType = sliceUnsigned(raw, bit);
                    require(sliceType <= 9 && sliceType % 5 <= 2, u"unsupported AVC slice type"_s);
                } else {
                    bit = (type >= 16 && type <= 21) ? 2 : 1;
                }
                require(sliceUnsigned(raw, bit) == headers.pictureParameterSet,
                        u"slice refers to an unavailable video picture parameter set"_s);
                ++slices;
            }
            require(file.seek(nalStart + size), u"failed seeking to the next video NAL"_s);
        }
        require(slices > 0, u"video packet contains no coded picture"_s);
        result.push_back(slices);
        demuxedOffset = end;
    }
    require(!matroska || demuxedOffset == file.size(), u"Matroska video packet sizes changed while demuxing"_s);
    return result;
}

struct Box {
    qint64 payload;
    qint64 end;
};

std::vector<Box> childBoxes(QFile &file, Box parent, QByteArrayView name)
{
    std::vector<Box> found;
    require(parent.payload <= parent.end && file.seek(parent.payload), u"invalid ISO media box offset"_s);
    while (file.pos() < parent.end) {
        const auto begin = file.pos();
        require(parent.end - begin >= 8, u"truncated ISO media box"_s);
        const auto header = file.read(8);
        require(header.size() == 8, u"could not read ISO media box header"_s);
        const QByteArrayView type = QByteArrayView(header).sliced(4, 4);
        quint64 size = unsignedAt(header, 0, 4);
        if (size == 1) {
            require(parent.end - begin >= 16, u"truncated extended ISO media box"_s);
            const auto extension = file.read(8);
            size = (quint64{unsignedAt(extension, 0, 4)} << 32) | unsignedAt(extension, 4, 4);
        } else if (size == 0) {
            size = static_cast<quint64>(parent.end - begin);
        }
        require(size >= static_cast<quint64>(file.pos() - begin) &&
                    size <= static_cast<quint64>(parent.end - begin), u"invalid ISO media box size"_s);
        const auto end = begin + static_cast<qint64>(size);
        if (type == name)
            found.push_back({file.pos(), end});
        require(file.seek(end), u"could not seek past ISO media box"_s);
    }
    return found;
}

Box childBox(QFile &file, Box parent, QByteArrayView name)
{
    const auto found = childBoxes(file, parent, name);
    require(found.size() == 1, u"expected one ISO media box %1"_s.arg(QString::fromLatin1(name)));
    return found.front();
}

quint32 boxWord(QFile &file, Box box, qint64 offset)
{
    require(offset >= 0 && offset <= box.end - box.payload - 4 && file.seek(box.payload + offset),
            u"incomplete ISO media box field"_s);
    return unsignedAt(file.read(4), 0, 4);
}

bool hasUntrimmedFragmentEdits(QFile &file, Box track)
{
    const auto edits = childBoxes(file, track, "edts");
    if (edits.empty())
        return true;
    if (edits.size() != 1)
        return false;
    const auto list = childBox(file, edits.front(), "elst");
    // FFmpeg writes an open-ended, unit-rate edit starting at media time
    // zero, optionally preceded by an empty edit for the leading offset.
    const auto version = boxWord(file, list, 0);
    const auto count = boxWord(file, list, 4);
    if ((version != 0 && version != 0x01000000) || (count != 1 && count != 2))
        return false;
    const qint64 timeBytes = version == 0 ? 4 : 8;
    const qint64 entrySize = 2 * timeBytes + 4;
    for (quint32 i = 0; i < count; ++i) {
        const auto offset = 8 + i * entrySize;
        const bool empty = count == 2 && i == 0;
        if (boxWord(file, list, offset + 2 * timeBytes) != 0x10000)
            return false;
        for (qint64 word = 0; word < timeBytes; word += 4) {
            if ((!empty && boxWord(file, list, offset + word) != 0) ||
                boxWord(file, list, offset + timeBytes + word) != (empty ? 0xffffffffu : 0))
                return false;
        }
    }
    return true;
}

} // namespace

void inspectVideoHeaders(Media &media, VideoTiming &timing, const Cancel &cancel)
{
    const bool avc = media.video.parameter(u"codec_name"_s) == u"h264"_s;
    const auto sets = traceParameterSets(media, avc, cancel);
    const auto headers = avc ? avcHeaders(sets) : hevcHeaders(sets);
    const auto config = decodeExtradata(media.video.parameter(u"extradata"_s));
    (void)rewrittenConfiguration(config, headers, headers.declared);
    // A demuxer or decoder may omit this field. The parameter sets and
    // slices still have to prove progressive coding before retiming.
    const auto order = media.video.parameters.value(u"field_order"_s).toString();
    require(order.isEmpty() || order == u"unknown"_s || order == u"progressive"_s,
            u"container declares field-coded video"_s);

    timing.slices = pictureSlices(media, headers, config, cancel);
    timing.headers = headers;
    for (const auto &[key, value] : {std::pair{u"width"_s, headers.displayWidth}, {u"height"_s, headers.displayHeight}}) {
        if (media.video.parameters.value(key).toInt() <= 0)
            media.video.parameters.insert(key, value);
    }
}

void verifyMovCoverArtClocks(const QString &path)
{
    QFile file(path);
    require(file.open(QIODevice::ReadOnly), file.errorString());
    const auto moov = childBox(file, {0, file.size()}, "moov");
    const auto udta = childBox(file, moov, "udta");
    auto meta = childBox(file, udta, "meta");
    require(meta.end - meta.payload >= 4, u"incomplete ISO media metadata box"_s);
    meta.payload += 4; // FullBox version and flags.
    const auto ilst = childBox(file, meta, "ilst");
    (void)childBox(file, ilst, "covr");

    // FFmpeg creates an attached stream from covr without a media track.
    // Require an explicit clock for every real track before accepting its warning.
    const auto tracks = childBoxes(file, moov, "trak");
    require(!tracks.empty(), u"cover art source has no media tracks"_s);
    for (const auto track : tracks) {
        const auto mdia = childBox(file, track, "mdia");
        const auto mdhd = childBox(file, mdia, "mdhd");
        const auto bytes = std::min<qint64>(24, mdhd.end - mdhd.payload);
        require(file.seek(mdhd.payload), u"could not seek to the media timescale"_s);
        const auto header = file.read(bytes);
        const auto version = byteAt(header, 0);
        require(version == 0 || version == 1, u"unknown ISO media header version"_s);
        require(unsignedAt(header, version == 0 ? 12 : 20, 4) > 0,
                u"source media track has no explicit timescale"_s);
    }
}

std::vector<quint32> aacFragmentDurations(const QString &path, int rate, size_t packetCount, const Cancel &cancel)
{
    QFile file(path);
    require(file.open(QIODevice::ReadOnly), file.errorString());
    const Box root{0, file.size()};
    const auto fragments = childBoxes(file, root, "moof");
    if (fragments.empty())
        return {};
    const auto movie = childBox(file, root, "moov");
    quint32 trackId = 0;
    for (const auto track : childBoxes(file, movie, "trak")) {
        const auto media = childBox(file, track, "mdia");
        if (boxWord(file, childBox(file, media, "hdlr"), 8) != 0x736f756e) // soun
            continue;
        const auto header = childBox(file, track, "tkhd");
        const auto clock = childBox(file, media, "mdhd");
        const auto clockVersion = boxWord(file, clock, 0) >> 24;
        const auto headerVersion = boxWord(file, header, 0) >> 24;
        if (trackId || clockVersion > 1 || headerVersion > 1 || !hasUntrimmedFragmentEdits(file, track))
            return {};
        if (boxWord(file, clock, clockVersion == 0 ? 12 : 20) != static_cast<quint32>(rate))
            return {};
        // Reject a hybrid file whose initialization segment contains samples.
        const auto table = childBox(file, childBox(file, media, "minf"), "stbl");
        if (boxWord(file, childBox(file, table, "stsz"), 8) != 0)
            return {};
        trackId = boxWord(file, header, headerVersion == 0 ? 12 : 20);
        if (!trackId)
            return {};
    }
    if (!trackId)
        return {};
    quint32 trackDefault = 0;
    for (const auto defaults : childBoxes(file, childBox(file, movie, "mvex"), "trex")) {
        if (boxWord(file, defaults, 4) == trackId)
            trackDefault = boxWord(file, defaults, 12);
    }
    std::vector<quint32> durations;
    durations.reserve(packetCount);
    for (const auto fragment : fragments) {
        checkCancelled(cancel);
        for (const auto track : childBoxes(file, fragment, "traf")) {
            const auto header = childBox(file, track, "tfhd");
            if (boxWord(file, header, 4) != trackId)
                continue;
            const auto flags = boxWord(file, header, 0);
            const auto defaultDuration = flags & 8
                ? boxWord(file, header, 8 + ((flags & 1) ? 8 : 0) + ((flags & 2) ? 4 : 0))
                : trackDefault;
            for (const auto run : childBoxes(file, track, "trun")) {
                const auto fields = boxWord(file, run, 0);
                const auto count = boxWord(file, run, 4);
                if (count == 0)
                    continue;
                if (count > packetCount - durations.size())
                    return {};
                const qint64 start = 8 + ((fields & 1) ? 4 : 0) + ((fields & 4) ? 4 : 0);
                qint64 stride = 0;
                for (const auto field : {0x100u, 0x200u, 0x400u, 0x800u}) {
                    if (fields & field)
                        stride += 4;
                }
                if (run.end - run.payload != start + count * stride)
                    return {};
                if (fields & 0x100) {
                    for (quint32 i = 0; i < count; ++i) {
                        checkCancelled(cancel);
                        durations.push_back(boxWord(file, run, start + i * stride));
                    }
                } else {
                    durations.insert(durations.end(), count, defaultDuration);
                }
            }
        }
    }
    if (durations.size() != packetCount)
        return {};
    return durations;
}

QByteArray videoConfiguration(const Media &media, CodecLimits target)
{
    require(media.videoTiming && media.videoTiming->headers, u"missing verified video decoder configuration"_s);
    return rewrittenConfiguration(decodeExtradata(media.video.parameter(u"extradata"_s)),
                                  *media.videoTiming->headers, target);
}

void patchStagedConfiguration(const QString &path, const Media &media, CodecLimits target)
{
    const auto &headers = *media.videoTiming->headers;
    if (target == headers.declared)
        return;
    QFile file(path);
    require(file.open(QIODevice::ReadWrite), file.errorString());
    Box box{0, file.size()};
    for (const auto &name : {"moov", "trak", "mdia", "minf", "stbl", "stsd"})
        box = childBox(file, box, name);
    require(box.end - box.payload >= 8, u"incomplete staged MP4 sample description"_s);
    box.payload += 8; // FullBox version/flags and sample entry count.
    box = childBox(file, box, headers.avc ? "avc1" : "hvc1");
    require(box.end - box.payload >= 78, u"incomplete staged visual sample entry"_s);
    box.payload += 78; // ISO VisualSampleEntry fields.
    box = childBox(file, box, headers.avc ? "avcC" : "hvcC");
    const auto codec = media.video.parameter(u"codec_name"_s);
    const auto original = decodeExtradata(media.video.parameter(u"extradata"_s));
    require(box.end - box.payload == original.size() && file.seek(box.payload),
            u"staged video decoder configuration changed size"_s);
    const auto staged = file.read(original.size());
    require(sameConfiguration(codec, original, staged), u"staged decoder configuration differs from source"_s);
    const auto rewritten = rewrittenConfiguration(staged, headers, target);
    require(sameConfiguration(codec, videoConfiguration(media, target), rewritten) &&
                file.seek(box.payload) && file.write(rewritten) == rewritten.size() && file.flush(),
            u"could not write the verified staged decoder configuration"_s);
}

} // namespace spoolcut::detail
