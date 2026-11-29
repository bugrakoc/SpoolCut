// SPDX-License-Identifier: GPL-3.0-only
#include "detail.h"

#include <QRegularExpression>

#include <algorithm>
#include <map>
#include <numeric>

using namespace Qt::StringLiterals;

namespace spoolcut {

double PlaybackRatio::multiplier() const
{
    return static_cast<double>(numerator) / static_cast<double>(denominator);
}

QString PlaybackRatio::fraction() const
{
    return u"%1/%2"_s.arg(numerator).arg(denominator);
}

const std::vector<TimeBase> &timelineFpsPresets()
{
    static const std::vector<TimeBase> rates{
        {24000, 1001}, {24, 1}, {25, 1}, {30000, 1001}, {30, 1}, {48000, 1001},
        {48, 1}, {50, 1}, {60000, 1001}, {60, 1}, {100, 1}, {120000, 1001}, {120, 1}};
    return rates;
}

TimeBase validatedTimelineFps(TimeBase rate)
{
    detail::require(rate.numerator > 0 && rate.denominator > 0 &&
                        rate.numerator <= detail::Wide{120} * rate.denominator,
                    u"timeline FPS must be positive and at most 120 fps"_s);
    const auto divisor = std::gcd(rate.numerator, rate.denominator);
    return {rate.numerator / divisor, rate.denominator / divisor};
}

namespace detail {
namespace {

qint64 rounded(Wide numerator, Wide denominator)
{
    return checkedTicks((numerator + (numerator < 0 ? -denominator : denominator) / 2) / denominator,
                        u"video playback clock overflows"_s);
}

std::optional<TimeBase> probeRate(const QString &text)
{
    try {
        return validatedTimelineFps(parseTimeBase(text));
    } catch (const Error &) {
        return {};
    }
}

bool nearPeriod(TimeBase rate, TimeBase base, Wide delta, qint64 intervals = 1)
{
    const Wide actual = delta * base.numerator * rate.numerator;
    const Wide expected = Wide{intervals} * base.denominator * rate.denominator;
    const Wide tick = Wide{base.numerator} * rate.numerator;
    return actual >= expected - tick && actual <= expected + tick;
}

bool verifyCodecTiming(const Media &media, bool avc, const Cancel &cancel)
{
    const auto types = avc ? u"6|7|8|13|15"_s : u"32-34|39|40"_s;
    const auto trace = QString::fromUtf8(runTool(u"ffmpeg"_s,
        {u"-nostdin"_s, u"-hide_banner"_s, u"-nostats"_s, u"-v"_s, u"info"_s, u"-xerror"_s,
         u"-protocol_whitelist"_s, u"file"_s, u"-f"_s, media.demuxer, u"-i"_s, mediaPath(media.path),
         u"-map"_s, u"0:%1"_s.arg(media.video.index), u"-c"_s, u"copy"_s,
         u"-bsf:v"_s, u"filter_units=pass_types=%1,trace_headers"_s.arg(types), u"-f"_s, u"null"_s, u"-"_s},
         cancel, ToolOutput::Diagnostics));

    const QRegularExpression constrained(uR"(\b(?:fixed_frame_rate_flag|.*hrd_parameters_present_flag|.*poc_proportional_to_timing_flag|pic_struct_present_flag|frame_field_info_present_flag|field_seq_flag|general_interlaced_source_flag)\s+[01]+\s+=\s+1\b)"_s);
    const QRegularExpression vpsHrd(uR"(\bvps_num_hrd_parameters\s+[01]+\s+=\s+[1-9]\d*\b)"_s);
    require(trace.contains(u"Sequence Parameter Set"_s) && !constrained.match(trace).hasMatch() && !vpsHrd.match(trace).hasMatch(),
            u"video-only editing requires progressive video without fixed codec timing or HRD"_s);

    const QRegularExpression sei(uR"((?:(\bff_byte\s+11111111\s+=\s+255)[^\n]*\n[^\n]*)?\blast_payload_type_byte\s+[01]+\s+=\s+(\d+)\b)"_s);
    for (auto matches = sei.globalMatch(trace); matches.hasNext();) {
        const auto message = matches.next();
        require(message.captured(1).isEmpty() && message.captured(2) == u"5"_s,
                u"video-only editing does not support this SEI metadata"_s);
    }

    const auto packetTrace = trace.indexOf(u"] Packet:"_s);
    const QRegularExpression parameters(u"(?:Video|Sequence|Picture) Parameter Set"_s);
    require(packetTrace < 0 || !parameters.match(trace, packetTrace).hasMatch(),
            u"video-only editing requires all parameter sets in the decoder configuration"_s);
    const auto fieldOrder = media.video.parameters.value(u"field_order"_s).toString();
    // Some HEVC cameras omit field_order and the general source flags.
    // An explicit SPS field_seq_flag of zero still identifies frame coding.
    const QRegularExpression frameSequence(uR"(\bfield_seq_flag\s+0\s+=\s+0\b)"_s);
    require(fieldOrder == u"progressive"_s ||
                (!avc && (fieldOrder.isEmpty() || fieldOrder == u"unknown"_s) && frameSequence.match(trace).hasMatch()),
            u"retiming requires verified progressive or frame-coded video"_s);
    if (avc)
        return false;
    const QRegularExpression tierFlag(uR"(\bgeneral_tier_flag\s+[01]\s+=\s+([01])\b)"_s);
    std::optional<bool> highTier;
    for (auto matches = tierFlag.globalMatch(trace); matches.hasNext();) {
        const bool flag = matches.next().captured(1) == u"1"_s;
        require(!highTier || *highTier == flag, u"HEVC parameter sets disagree on the decoder tier"_s);
        highTier = flag;
    }
    require(highTier.has_value(), u"HEVC decoder tier could not be verified"_s);
    return *highTier;
}

struct DecoderBudget {
    qint64 pictureWork;
    qint64 workPerSecond;
    qint64 bitsPerSecond = 0;
    qint64 codedBufferBits = 0;
};

std::optional<DecoderBudget> decoderBudget(const Media &media)
{
    const auto &video = media.video;
    const auto level = video.parameters.value(u"level"_s).toInt();
    const auto width = video.parameters.value(u"coded_width"_s).toInt();
    const auto height = video.parameters.value(u"coded_height"_s).toInt();
    if (width <= 0 || height <= 0)
        return {};
    // AVC MaxMBPS from H.264 Annex A. level_idc 11 can represent 1b.
    static const std::map<int, qint64> avcLimits{
        {9, 1485}, {10, 1485}, {11, 1485}, {12, 6000}, {13, 11880}, {20, 11880},
        {21, 19800}, {22, 20250}, {30, 40500}, {31, 108000}, {32, 216000},
        {40, 245760}, {41, 245760}, {42, 522240}, {50, 589824}, {51, 983040},
        {52, 2073600}, {60, 4177920}, {61, 8355840}, {62, 16711680}};
    if (video.parameter(u"codec_name"_s) == u"h264"_s) {
        const auto limit = avcLimits.find(level);
        if (limit == avcLimits.end())
            return {};
        return DecoderBudget{((qint64{width} + 15) / 16) * ((qint64{height} + 15) / 16), limit->second};
    }

    struct HevcLevel {
        qint64 lumaSamplesPerSecond;
        int mainKilobitsPerSecond;
        int highKilobitsPerSecond;
        int mainBufferKilobits;
    };
    // H.265 Annex A Main/Main 10 MaxLumaSr, MaxBR and MaxCPB.
    // For these levels High-tier MaxCPB has the same numeric value as MaxBR.
    static const std::map<int, HevcLevel> hevcLimits{
        {30, {552960, 128, 0, 350}}, {60, {3686400, 1500, 0, 1500}},
        {63, {7372800, 3000, 0, 3000}}, {90, {16588800, 6000, 0, 6000}},
        {93, {33177600, 10000, 0, 10000}}, {120, {66846720, 12000, 30000, 12000}},
        {123, {133693440, 20000, 50000, 20000}}, {150, {267386880, 25000, 100000, 25000}},
        {153, {534773760, 40000, 160000, 40000}}, {156, {1069547520, 60000, 240000, 60000}},
        {180, {1069547520, 60000, 240000, 60000}}, {183, {2139095040, 120000, 480000, 120000}},
        {186, {4278190080, 240000, 800000, 240000}}};
    const auto limit = hevcLimits.find(level);
    if (limit == hevcLimits.end())
        return {};
    const auto [work, mainRate, highRate, mainBuffer] = limit->second;
    const auto profile = video.parameters.value(u"profile"_s).toString();
    const auto pixels = qint64{width} * height;
    if (profile != u"Main"_s && profile != u"Main 10"_s)
        return DecoderBudget{pixels, work};
    if (media.videoTiming->hevcHighTier && highRate == 0)
        return {};
    // Count the entire packet against the unscaled VCL budget. This also
    // counts length prefixes and non-VCL bytes against the smaller budget.
    const auto rate = media.videoTiming->hevcHighTier ? highRate : mainRate;
    const auto buffer = media.videoTiming->hevcHighTier ? highRate : mainBuffer;
    return DecoderBudget{pixels, work, qint64{rate} * 1000, qint64{buffer} * 1000};
}

} // namespace

qint64 frameTime(TimeBase rate, Wide frames, qint64 ticksPerSecond)
{
    return rounded(frames * rate.denominator * ticksPerSecond, rate.numerator);
}

qint64 frameNumber(TimeBase rate, TimeBase source, Wide ticks)
{
    return rounded(ticks * source.numerator * rate.numerator, Wide{source.denominator} * rate.denominator);
}

qint64 videoTimeNs(TimeBase base, Wide ticks, PlaybackRatio speed)
{
    const auto time = ticks * base.numerator * 1'000'000'000;
    const auto whole = checkedTicks(time / base.denominator, u"source timestamp overflows"_s);
    const auto scaled = Wide{whole} * speed.denominator;
    const auto remainder = (scaled % speed.numerator) * base.denominator +
                           (time % base.denominator) * speed.denominator;
    return checkedTicks(scaled / speed.numerator + rounded(remainder, Wide{base.denominator} * speed.numerator),
                        u"video playback clock overflows"_s);
}

qint64 videoClockUs(Wide nanoseconds)
{
    return rounded(nanoseconds, 1000);
}

qint64 presentationOffsetUs(const Media &media, const PlannedClip &clip, qint64 pts)
{
    const auto ticks = Wide{pts} - clip.clip.inPts;
    if (media.audio)
        return checkedTicks(Wide{micros(media.videoBase, pts)} - micros(media.videoBase, clip.clip.inPts),
                            u"relative video timestamp overflows"_s);
    if (!clip.gridRate)
        return videoClockUs(videoTimeNs(media.videoBase, ticks, clip.speed));
    const auto frame = frameNumber(*media.nominalRate, media.videoBase, ticks);
    return frameTime(*clip.gridRate, frame, 1'000'000);
}

qint64 decodeOffsetUs(const Media &media, const PlannedClip &clip, qsizetype ordinal)
{
    if (clip.gridRate)
        return frameTime(*clip.gridRate, ordinal, 1'000'000);
    const auto &first = media.videoPackets[static_cast<size_t>(clip.videoPackets.start)];
    const auto &packet = media.videoPackets[static_cast<size_t>(clip.videoPackets.start + ordinal)];
    require(first.dts && packet.dts, u"preserving video timing requires valid decode timestamps"_s);
    return videoClockUs(videoTimeNs(media.videoBase, Wide{*packet.dts} - *first.dts, clip.speed));
}

void classifyTiming(Media &media, const Cancel &cancel)
{
    const auto base = media.videoBase;
    if (compare(base, 1, {1, 1000}, 1) > 0)
        return;
    const auto &packets = media.videoPackets;
    std::vector<qint64> points;
    points.reserve(packets.size());
    for (const auto &packet : packets)
        points.push_back(*packet.pts);
    std::sort(points.begin(), points.end());

    const auto reported = probeRate(media.video.reportedFrameRate);
    const auto average = probeRate(media.video.averageFrameRate);
    // A reported rate must agree with packet spacing. The average is only
    // an additional candidate for a clip that passes the complete grid check.
    auto candidates = timelineFpsPresets();
    if (average)
        candidates.insert(candidates.begin(), *average);
    if (reported)
        candidates.insert(candidates.begin(), *reported);
    for (const auto rate : candidates) {
        checkCancelled(cancel);
        if (points.size() < 2 && rate != reported)
            continue;
        if (!nearPeriod(rate, base, Wide{media.videoEndPts} - points.front(),
                        static_cast<qint64>(points.size())))
            continue;
        bool onGrid = true;
        for (size_t i = 1; i < points.size() && onGrid; ++i)
            onGrid = nearPeriod(rate, base, Wide{points[i]} - points.front(), static_cast<qint64>(i));
        if (!onGrid)
            continue;
        media.nominalRate = rate;
        media.timing = FrameTiming::Constant;
        break;
    }

    const auto variableTiming = [&](TimeBase rate, bool requireGrid) {
        size_t regular = 0;
        bool onlySmallDeviations = true;
        bool onLattice = true;
        bool regularRunsMatch = true;
        size_t runStart = 0;
        qint64 previousFrame = 0;
        for (size_t i = 1; i < points.size(); ++i) {
            const auto delta = Wide{points[i]} - points[i - 1];
            if (nearPeriod(rate, base, delta)) {
                ++regular;
                if (requireGrid && regularRunsMatch)
                    regularRunsMatch = nearPeriod(rate, base, Wide{points[i]} - points[runStart],
                                                  static_cast<qint64>(i - runStart));
            } else {
                runStart = i;
                const Wide actual = delta * base.numerator * rate.numerator * 4;
                const Wide expected = Wide{base.denominator} * rate.denominator;
                onlySmallDeviations &= actual >= 3 * expected && actual <= 5 * expected;
            }
            if (requireGrid && onLattice) {
                const auto fromStart = Wide{points[i]} - points.front();
                const auto frame = frameNumber(rate, base, fromStart);
                onLattice = frame > previousFrame && nearPeriod(rate, base, fromStart, frame);
                previousFrame = frame;
            }
        }
        const auto gaps = points.size() - 1;
        // Stream rates may describe an average or a timestamp GCD. Require
        // at least three quarters of intervals to support the nominal cadence.
        if (regular < gaps - gaps / 4)
            return FrameTiming::Unknown;
        const Wide tail = (Wide{media.videoEndPts} - points.back()) * base.numerator * rate.numerator;
        const Wide period = Wide{base.denominator} * rate.denominator;
        const Wide tick = Wide{base.numerator} * rate.numerator;
        if (regularRunsMatch && gaps - regular <= std::max<size_t>(1, gaps / 200) && onlySmallDeviations &&
            tail > 0 && tail <= period + tick)
            return FrameTiming::Irregular;
        return onLattice ? FrameTiming::Variable : FrameTiming::Unknown;
    };
    if (!media.nominalRate && points.size() >= 3) {
        if (reported) {
            media.timing = variableTiming(*reported, false);
            if (media.timing != FrameTiming::Unknown)
                media.nominalRate = reported;
        }
        if (!media.nominalRate) {
            // Some muxers report an average or the greatest common divisor
            // of the intervals. Require one candidate supported by the full
            // packet lattice or by the established boundary-irregular test.
            for (const auto rate : timelineFpsPresets()) {
                checkCancelled(cancel);
                const auto timing = variableTiming(rate, true);
                if (timing == FrameTiming::Unknown)
                    continue;
                if (media.nominalRate) {
                    media.nominalRate.reset();
                    media.timing = FrameTiming::Unknown;
                    break;
                }
                media.nominalRate = rate;
                media.timing = timing;
            }
        }
    }

    if (media.audio || !media.nominalRate)
        return;
    VideoTiming timing;
    const bool onGrid = media.timing == FrameTiming::Constant;
    if (onGrid)
        timing.reorderFrames = 0;
    for (size_t i = 0; i < packets.size(); ++i) {
        const auto &packet = packets[i];
        if (onGrid) {
            const auto frame = frameNumber(*media.nominalRate, base, Wide{*packet.pts} - points.front());
            timing.reorderFrames = std::max(*timing.reorderFrames, static_cast<qint64>(i) - frame);
        }
        bool validSize = false;
        const auto bytes = packet.size.toLongLong(&validSize);
        require(validSize && bytes > 0, u"video packet has no valid size"_s);
        timing.largestPacket = std::max(timing.largestPacket, bytes);
    }
    try {
        timing.hevcHighTier = verifyCodecTiming(media, media.video.parameter(u"codec_name"_s) == u"h264"_s, cancel);
    } catch (const Error &error) {
        checkCancelled(cancel);
        timing.retimeUnavailable = QString::fromUtf8(error.what());
    }
    media.videoTiming = std::move(timing);
}

PlaybackRatio playbackRatio(const Media &media, TimeBase timelineFps)
{
    timelineFps = validatedTimelineFps(timelineFps);
    require(media.nominalRate.has_value(), u"source nominal FPS is ambiguous from stream metadata and packet timing"_s);
    const auto source = *media.nominalRate;
    if (timelineFps == source)
        return {};
    const auto mismatch = u"source %1 fps cannot conform to timeline %2 fps: "_s
        .arg(source.fraction(), timelineFps.fraction());
    require(!media.audio, mismatch + u"speed changes require a video-only source. Audio remains at its original speed."_s);
    require(media.videoTiming.has_value(), mismatch + u"retiming requires verified packet timing"_s);
    require(media.videoTiming->retimeUnavailable.isEmpty(), mismatch + media.videoTiming->retimeUnavailable);
    const qint64 numerator = qint64{timelineFps.numerator} * source.denominator;
    const qint64 denominator = qint64{timelineFps.denominator} * source.numerator;
    require(Wide{numerator} * 2 >= denominator && numerator <= Wide{denominator} * 2,
            mismatch + u"the required speed is outside the validated 0.5× to 2× range"_s);
    const auto budget = decoderBudget(media);
    const auto level = media.video.parameters.value(u"level"_s).toInt();
    const bool avc = media.video.parameter(u"codec_name"_s) == u"h264"_s;
    const Wide frequency = timelineFps.numerator;
    const Wide scale = timelineFps.denominator;
    require(budget && (numerator <= denominator || level >= (avc ? 40 : 120)) &&
                budget->pictureWork * frequency <= budget->workPerSecond * scale &&
                (budget->bitsPerSecond > 0 || media.videoTiming->largestPacket * frequency * 8 <= 12'000'000 * scale),
            mismatch + u"the required speed exceeds the verified video decoder throughput limit"_s);
    const auto divisor = std::gcd(numerator, denominator);
    return {numerator / divisor, denominator / divisor};
}

void verifyRetimeLoad(const Media &media, const PlannedClip &clip)
{
    if (clip.speed == PlaybackRatio{})
        return;
    const auto budget = *decoderBudget(media);
    constexpr Wide microseconds = 1'000'000;
    const auto count = clip.videoPackets.end - clip.videoPackets.start;
    const Wide pictureRate = std::min(Wide{budget.workPerSecond}, Wide{budget.pictureWork} * 120);
    const Wide picture = budget.pictureWork * microseconds;
    Wide queuedWork = 0;
    Wide queuedBits = 0;
    Wide totalBits = 0;
    qint64 previousTime = 0;
    for (qsizetype i = 0; i < count; ++i) {
        const auto time = decodeOffsetUs(media, clip, i);
        const auto delta = time - previousTime;
        require(i == 0 || delta > 0, u"retiming makes decode timestamps collide at export precision"_s);
        // Model picture processing at the level's sustained rate. Allow one
        // picture of lookahead for bursts; repeated short intervals must drain.
        queuedWork = std::max(Wide{0}, queuedWork - delta * pictureRate) + picture;
        require(queuedWork <= 2 * picture, u"retimed video bursts exceed the decoder picture-processing budget"_s);
        if (budget.bitsPerSecond > 0) {
            const auto &packet = media.videoPackets[static_cast<size_t>(clip.videoPackets.start + i)];
            const Wide bits = Wide{packet.size.toLongLong()} * 8 * microseconds;
            totalBits += bits;
            queuedBits = std::max(Wide{0}, queuedBits - Wide{delta} * budget.bitsPerSecond) + bits;
            require(queuedBits <= budget.codedBufferBits * microseconds,
                    u"retimed HEVC bursts exceed the declared tier and level's coded buffer"_s);
        }
        previousTime = time;
    }
    // A clip span is the difference of independently rounded endpoints.
    const Wide durationNs = Wide{clip.durationNs} + 1;
    require(budget.pictureWork * Wide{count} * 1'000'000'000 <= pictureRate * durationNs &&
                totalBits * 1000 <= budget.bitsPerSecond * durationNs,
            u"retimed video exceeds the sustained decoder throughput of the declared tier and level"_s);
}

} // namespace detail
} // namespace spoolcut
