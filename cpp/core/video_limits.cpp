// SPDX-License-Identifier: GPL-3.0-only
#include "detail.h"

#include <algorithm>

using namespace Qt::StringLiterals;

namespace spoolcut::detail {
namespace {

struct AvcLevel {
    int id;
    int frameMacroblocks;
    int macroblocksPerSecond;
    int dpbMacroblocks;
    int bitRateUnits;
    int cpbUnits;
    int minCr;
    int sliceRate = 0;
};

struct HevcLevel {
    int id;
    int lumaPictureSize;
    qint64 lumaSamplesPerSecond;
    int mainRate;
    int highRate;
    int mainCpb;
    int mainMinCr;
    int slices;
    int tileRows;
    int tileColumns;
};

// H.264 Annex A, Tables A-1, A-2 and A-4. Level 1b variants require
// distinct constraint signaling and are excluded from the rewrite envelope.
constexpr AvcLevel avcLevels[]{
    {10, 99, 1485, 396, 64, 175, 2},
    {11, 396, 3000, 900, 192, 500, 2},
    {12, 396, 6000, 2376, 384, 1000, 2},
    {13, 396, 11880, 2376, 768, 2000, 2},
    {20, 396, 11880, 2376, 2000, 2000, 2},
    {21, 792, 19800, 4752, 4000, 4000, 2},
    {22, 1620, 20250, 8100, 4000, 4000, 2},
    {30, 1620, 40500, 8100, 10000, 10000, 2, 22},
    {31, 3600, 108000, 18000, 14000, 14000, 4, 60},
    {32, 5120, 216000, 20480, 20000, 20000, 4, 60},
    {40, 8192, 245760, 32768, 20000, 25000, 4, 60},
    {41, 8192, 245760, 32768, 50000, 62500, 2, 24},
    {42, 8704, 522240, 34816, 50000, 62500, 2, 24},
    {50, 22080, 589824, 110400, 135000, 135000, 2, 24},
    {51, 36864, 983040, 184320, 240000, 240000, 2, 24},
    {52, 36864, 2073600, 184320, 240000, 240000, 2, 24},
    {60, 139264, 4177920, 696320, 240000, 240000, 2, 24},
    {61, 139264, 8355840, 696320, 480000, 480000, 2, 24},
    {62, 139264, 16711680, 696320, 800000, 800000, 2, 24},
};

// H.265 Annex A, Tables A.8–A.10, profiles Main and Main 10.
constexpr HevcLevel hevcLevels[]{
    {30, 36864, 552960, 128, 0, 350, 2, 16, 1, 1},
    {60, 122880, 3686400, 1500, 0, 1500, 2, 16, 1, 1},
    {63, 245760, 7372800, 3000, 0, 3000, 2, 20, 1, 1},
    {90, 552960, 16588800, 6000, 0, 6000, 2, 30, 2, 2},
    {93, 983040, 33177600, 10000, 0, 10000, 2, 40, 3, 3},
    {120, 2228224, 66846720, 12000, 30000, 12000, 4, 75, 5, 5},
    {123, 2228224, 133693440, 20000, 50000, 20000, 4, 75, 5, 5},
    {150, 8912896, 267386880, 25000, 100000, 25000, 6, 200, 11, 10},
    {153, 8912896, 534773760, 40000, 160000, 40000, 8, 200, 11, 10},
    {156, 8912896, 1069547520, 60000, 240000, 60000, 8, 200, 11, 10},
    {180, 35651584, 1069547520, 60000, 240000, 60000, 8, 600, 22, 20},
    {183, 35651584, 2139095040, 120000, 480000, 120000, 8, 600, 22, 20},
    {186, 35651584, 4278190080, 240000, 800000, 240000, 8, 600, 22, 20},
};

struct AccessUnit {
    qint64 decodeUs;
    qint64 presentationUs;
    qint64 bytes;
    int slices;
};

struct TimelineLoad {
    std::vector<AccessUnit> packets;
    qint64 shortestPresentationUs = 0;
    qint64 shortestDecodeUs = 0;
    qint64 durationUs = 0;
    Wide bytes = 0;
};

TimelineLoad measureLoad(const std::vector<VideoSelection> &clips, const Cancel &cancel,
                         const std::vector<const Packet *> *output = nullptr,
                         TimeBase base = {1, 1}, bool matroska = false)
{
    TimelineLoad load;
    std::vector<qint64> presentation;
    for (const auto &[media, clip] : clips) {
        const auto &timing = *media->videoTiming;
        std::vector<std::pair<qint64, qsizetype>> presentationOrder;
        for (auto i = clip->videoPackets.start; i < clip->videoPackets.end; ++i) {
            checkCancelled(cancel);
            const auto ordinal = static_cast<size_t>(i);
            const auto &packet = media->videoPackets[ordinal];
            const auto decode = checkedTicks(Wide{clip->timelineStartUs} + decodeOffsetUs(*media, *clip, i - clip->videoPackets.start),
                                             u"retimed decode clock overflows"_s);
            const auto pts = checkedTicks(Wide{clip->timelineStartUs} + presentationOffsetUs(*media, *clip, *packet.pts),
                                          u"retimed presentation clock overflows"_s);
            const auto bytes = packet.size.toLongLong(); // Validated during the NAL walk.
            presentationOrder.emplace_back(pts, i - clip->videoPackets.start);
            if (output) {
                const auto &actual = *output->at(load.packets.size());
                load.packets.push_back({matroska ? decode : micros(base, *actual.dts),
                                        micros(base, *actual.pts), bytes, timing.slices[ordinal]});
            } else {
                load.packets.push_back({decode, pts, bytes, timing.slices[ordinal]});
            }
            load.bytes += bytes;
        }
        std::sort(presentationOrder.begin(), presentationOrder.end());
        for (size_t i = 0; i < presentationOrder.size(); ++i) {
            require(presentationOrder[i].second - static_cast<qsizetype>(i) <= timing.headers->reorderPictures,
                    u"picture reordering exceeds the declared decoder configuration"_s);
        }
        load.durationUs = checkedTicks(Wide{load.durationUs} + clip->durationUs, u"retimed timeline duration overflows"_s);
    }
    load.shortestDecodeUs = load.durationUs;
    load.shortestPresentationUs = load.durationUs;
    presentation.reserve(load.packets.size());
    for (size_t i = 0; i < load.packets.size(); ++i) {
        presentation.push_back(load.packets[i].presentationUs);
        if (i != 0)
            load.shortestDecodeUs = std::min(load.shortestDecodeUs, load.packets[i].decodeUs - load.packets[i - 1].decodeUs);
    }
    std::sort(presentation.begin(), presentation.end());
    for (size_t i = 1; i < presentation.size(); ++i)
        load.shortestPresentationUs = std::min(load.shortestPresentationUs, presentation[i] - presentation[i - 1]);
    require(load.shortestPresentationUs > 0 && load.shortestDecodeUs > 0,
            u"retimed pictures collide or overlap on the decode or presentation clock"_s);
    return load;
}

struct Budget {
    qint64 pictureWork;
    qint64 workPerSecond;
    qint64 pictureLimit;
    qint64 bitsPerSecond;
    qint64 bufferBits;
    int maxSlices;
    int slicesNumerator;
    int slicesDenominator;
    bool hevc;
    int tiles;
    int tilesPerSecond;
    int compressionNumerator;
    int compressionDenominator;
    int maximumPictureRate;
};

QString exceedsBudget(const TimelineLoad &load, const Budget &limits, qint64 muxClockUs, const Cancel &cancel)
{
    constexpr qint64 second = 1'000'000;
    // Each gap uses the worst direction of mux quantization for its two
    // endpoints. Apply the same bound once per CPB window, not per packet.
    const auto shortest = std::min(load.shortestDecodeUs - muxClockUs, load.shortestPresentationUs);
    if (shortest <= 0 || Wide{shortest} * limits.maximumPictureRate < second ||
        Wide{shortest} * limits.workPerSecond < Wide{limits.pictureWork} * second) {
        return u"picture-processing throughput exceeds %1 units/s at a %2 µs interval (%3 units/picture)"_s
            .arg(limits.workPerSecond).arg(shortest).arg(limits.pictureWork);
    }
    if (load.bytes * 8 * second > Wide{limits.bitsPerSecond} * load.durationUs)
        return u"sustained bitrate exceeds %1 bit/s"_s.arg(limits.bitsPerSecond);

    Wide queued = 0;
    qint64 previous = 0;
    for (size_t i = 0; i < load.packets.size(); ++i) {
        checkCancelled(cancel);
        const auto &au = load.packets[i];
        const auto interval = i == 0 ? 0 : au.decodeUs - previous;
        const auto gap = interval - muxClockUs;
        // In a VBR delivery schedule at the level's maximum input rate,
        // every removal window must fit the initial CPB plus bytes arriving
        // during the window. This recurrence finds the worst such window.
        queued = std::max(Wide{0}, queued - Wide{interval} * limits.bitsPerSecond) + Wide{au.bytes} * 8 * second;
        if (queued + Wide{muxClockUs} * limits.bitsPerSecond > Wide{limits.bufferBits} * second)
            return u"access unit %1 exceeds the %2-bit coded picture buffer at %3 bit/s"_s
                .arg(i + 1).arg(limits.bufferBits).arg(limits.bitsPerSecond);

        const Wide workBetween = i == 0 ? std::max(Wide{limits.pictureWork} * second,
                                                    Wide{limits.workPerSecond} * second / limits.maximumPictureRate)
                                         : Wide{limits.workPerSecond} * gap;
        if (limits.compressionNumerator > 0 &&
            Wide{au.bytes} * second * limits.compressionDenominator > workBetween * limits.compressionNumerator)
            return u"access unit %1 exceeds the level's maximum bytes per access unit"_s.arg(i + 1);

        const Wide sliceWork = i == 0 && limits.hevc ? Wide{limits.pictureWork} * second : workBetween;
        if (au.slices > limits.maxSlices ||
            (limits.slicesDenominator > 0 && (!limits.hevc || au.slices > 1) &&
             Wide{au.slices} * limits.slicesDenominator * second > limits.slicesNumerator * sliceWork))
            return u"access unit %1 exceeds the slice processing limit"_s.arg(i + 1);
        if (limits.tiles > 1) {
            const Wide tileBudget = i == 0 ? Wide{limits.tilesPerSecond / 120} * limits.pictureWork * second
                                           : Wide{limits.tilesPerSecond} * gap * limits.pictureLimit;
            if (Wide{limits.tiles} * limits.pictureLimit * second > tileBudget)
                return u"access unit %1 exceeds the tile processing limit"_s.arg(i + 1);
        }
        previous = au.decodeUs;
    }
    return {};
}

QString checkAvc(const VideoHeaders &header, const AvcLevel &level, int minimumSourceLevel,
                 const TimelineLoad &load, qint64 muxClockUs, const Cancel &cancel)
{
    const auto width = header.width / 16;
    const auto height = header.height / 16;
    const auto picture = qint64{width} * height;
    if (picture > level.frameMacroblocks || qint64{width} * width > 8LL * level.frameMacroblocks ||
        qint64{height} * height > 8LL * level.frameMacroblocks)
        return u"coded macroblock dimensions exceed the level's frame size limits"_s;
    if (picture * header.bufferPictures > level.dpbMacroblocks)
        return u"declared AVC decoded picture buffer exceeds the level's capacity"_s;
    // Crossing either boundary tightens the permitted motion-vector count,
    // or minimum bi-prediction partition size. Headers cannot prove those
    // coded macroblock properties. Preserve the original invariant limits.
    if ((minimumSourceLevel < 30 && level.id >= 30) || (minimumSourceLevel == 30 && level.id >= 31))
        return u"promotion would tighten AVC motion-vector or bi-prediction constraints"_s;
    if (header.profile == 110 && level.id < 60 && picture > 1620 && picture > level.frameMacroblocks / 4)
        return u"the maximum AVC High 10 macroblocks per slice cannot be established from the headers"_s;
    const qint64 factor = header.baseProfileCompatible ? 1000 :
                          header.profile == 110 ? 3000 : header.profile == 100 ? 1250 : 1000;
    const int sliceRate = header.profile == 66 ? 0 : level.sliceRate;
    const Budget limits{picture, level.macroblocksPerSecond, level.frameMacroblocks,
                        level.bitRateUnits * factor, level.cpbUnits * factor,
                        static_cast<int>(picture), 1, sliceRate, false,
                        1, 0, header.profile == 100 ? 384 : 0, level.minCr, level.id >= 60 ? 300 : 172};
    return exceedsBudget(load, limits, muxClockUs, cancel);
}

QString checkHevc(const VideoHeaders &header, const HevcLevel &level, bool highTier,
                  const TimelineLoad &load, qint64 muxClockUs, const Cancel &cancel)
{
    const auto picture = qint64{header.width} * header.height;
    if (picture > level.lumaPictureSize || qint64{header.width} * header.width > 8LL * level.lumaPictureSize ||
        qint64{header.height} * header.height > 8LL * level.lumaPictureSize)
        return u"coded luma dimensions exceed the level's picture size limits"_s;
    if (level.id >= 150 && header.ctbLog2 < 5)
        return u"HEVC levels 5 and above require 32- or 64-sample coding tree blocks"_s;
    const auto dpb = picture * 4 <= level.lumaPictureSize ? 16 : picture * 2 <= level.lumaPictureSize ? 12 :
                     picture * 4 <= 3LL * level.lumaPictureSize ? 8 : 6;
    if (header.bufferPictures > dpb)
        return u"declared HEVC decoded picture buffer exceeds the level's %1-picture capacity"_s.arg(dpb);
    if (header.tileRows > level.tileRows || header.tileColumns > level.tileColumns)
        return u"HEVC tile grid exceeds the level's tile limits"_s;
    const auto rate = qint64{highTier ? level.highRate : level.mainRate} * 1000;
    const auto cpb = qint64{highTier ? level.highRate : level.mainCpb} * 1000;
    const Budget limits{picture, level.lumaSamplesPerSecond, level.lumaPictureSize, rate, cpb,
                        level.slices, level.slices, level.lumaPictureSize, true, header.tileRows * header.tileColumns,
                        120 * level.tileRows * level.tileColumns, header.profile == 1 || header.baseProfileCompatible ? 12 : 15,
                        8 * (highTier ? 4 : level.mainMinCr), 300};
    return exceedsBudget(load, limits, muxClockUs, cancel);
}

} // namespace

QString codecDeclaration(bool avc, CodecLimits limits)
{
    const auto text = avc
        ? u"H.264 Level %1.%2"_s.arg(limits.level / 10).arg(limits.level % 10)
        : u"HEVC Level %1.%2 %3 Tier"_s.arg(limits.level / 30).arg((limits.level % 30) / 3)
                                      .arg(limits.highTier ? u"High"_s : u"Main"_s);
    return text;
}

std::optional<CodecLimits> verifyRetimeLoad(const std::vector<VideoSelection> &clips,
                                           const Cancel &cancel, qint64 muxClockUs)
{
    if (std::none_of(clips.begin(), clips.end(), [](const VideoSelection &selection) {
            return selection.clip->speed != PlaybackRatio{};
        })) {
        // A native-only timeline also needs a common declaration if its
        // decoder records differ in level or tier.
        if (clips.empty() || !clips.front().media->videoTiming || !clips.front().media->videoTiming->headers)
            return {};
        const auto declared = clips.front().media->videoTiming->headers->declared;
        if (std::all_of(clips.begin(), clips.end(), [&](const VideoSelection &selection) {
                const auto &timing = selection.media->videoTiming;
                return timing && timing->headers && timing->headers->declared == declared;
            }))
            return {};
    }
    require(!clips.empty(), u"missing video clips"_s);
    int lowest = 255;
    int highest = 0;
    bool highTier = false;
    for (const auto &[media, clip] : clips) {
        const auto &timing = media->videoTiming;
        require(timing && timing->headers,
                u"clip %1 needs verified video metadata for a common decoder configuration: %2"_s
                    .arg(clip->clip.source, timing ? timing->retimeUnavailable : u"missing packet timing"_s));
        const auto declared = timing->headers->declared;
        const auto known = timing->headers->avc
            ? std::any_of(std::begin(avcLevels), std::end(avcLevels), [&](const auto &level) { return declared.level == level.id; })
            : std::any_of(std::begin(hevcLevels), std::end(hevcLevels), [&](const auto &level) {
                  return declared.level == level.id && (!declared.highTier || level.highRate > 0);
              });
        require(known, u"unknown or invalid declared codec level or tier in clip %1"_s.arg(clip->clip.source));
        lowest = std::min(lowest, declared.level);
        highest = std::max(highest, declared.level);
        highTier |= declared.highTier;
    }
    const auto &header = *clips.front().media->videoTiming->headers;
    auto load = measureLoad(clips, cancel);
    load.shortestPresentationUs -= muxClockUs;
    load.durationUs -= muxClockUs;
    QString reason;
    QString finalReason;
    const auto recordFailure = [&](CodecLimits candidate, const QString &failure) {
        const auto message = u"%1: %2"_s.arg(codecDeclaration(header.avc, candidate), failure);
        if (reason.isEmpty())
            reason = message;
        finalReason = message;
    };
    if (header.avc) {
        for (const auto &level : avcLevels) {
            if (level.id < highest)
                continue;
            const CodecLimits candidate{level.id, false};
            const auto error = checkAvc(header, level, lowest, load, muxClockUs, cancel);
            if (error.isEmpty())
                return candidate;
            recordFailure(candidate, error);
        }
    } else {
        for (const auto &level : hevcLevels) {
            if (level.id < highest)
                continue;
            for (const bool tier : {false, true}) {
                if ((!tier && highTier) || (tier && level.highRate == 0))
                    continue;
                const CodecLimits candidate{level.id, tier};
                const auto error = checkHevc(header, level, tier, load, muxClockUs, cancel);
                if (error.isEmpty())
                    return candidate;
                recordFailure(candidate, error);
            }
        }
    }
    auto diagnostic = u"no sufficiently verified codec level or tier. %1"_s.arg(reason);
    if (finalReason != reason)
        diagnostic += u". Highest candidate: "_s + finalReason;
    throw Error(diagnostic);
}

void verifyExportVideoLoad(const Prepared &prepared, const std::vector<const Packet *> &packets,
                           TimeBase base, bool matroska, qint64 durationUs, const Cancel &cancel)
{
    if (!prepared.videoLimits)
        return;
    std::vector<VideoSelection> clips;
    int lowest = 255;
    for (const auto &clip : prepared.plan.clips) {
        const auto &source = prepared.sources.at(clip.clip.source);
        clips.push_back({&source, &clip});
        lowest = std::min(lowest, source.videoTiming->headers->declared.level);
    }
    const auto target = *prepared.videoLimits;
    const auto &headers = *clips.front().media->videoTiming->headers;
    auto load = measureLoad(clips, cancel, &packets, base, matroska);
    load.durationUs = durationUs;
    QString error;
    if (headers.avc) {
        const auto *level = std::find_if(std::begin(avcLevels), std::end(avcLevels),
                                         [&](const auto &entry) { return entry.id == target.level; });
        require(level != std::end(avcLevels), u"unknown target AVC level"_s);
        error = checkAvc(headers, *level, lowest, load, matroska ? 1000 : 0, cancel);
    } else {
        const auto *level = std::find_if(std::begin(hevcLevels), std::end(hevcLevels),
                                         [&](const auto &entry) { return entry.id == target.level; });
        require(level != std::end(hevcLevels), u"unknown target HEVC level"_s);
        error = checkHevc(headers, *level, target.highTier, load, matroska ? 1000 : 0, cancel);
    }
    require(error.isEmpty(), u"exported video exceeds the planned %1 limits: %2"_s
                                 .arg(codecDeclaration(headers.avc, target), error));
}

} // namespace spoolcut::detail
