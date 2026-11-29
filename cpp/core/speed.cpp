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

void verifyCodecTiming(const Media &media, bool avc, const Cancel &cancel)
{
    const auto types = avc ? u"6|7|8|13|15"_s : u"32-34|39|40"_s;
    const auto trace = QString::fromUtf8(runTool(u"ffmpeg"_s,
        {u"-nostdin"_s, u"-hide_banner"_s, u"-nostats"_s, u"-v"_s, u"info"_s, u"-xerror"_s,
         u"-protocol_whitelist"_s, u"file"_s, u"-f"_s, media.demuxer, u"-i"_s, mediaPath(media.path),
         u"-map"_s, u"0:%1"_s.arg(media.video.index), u"-c"_s, u"copy"_s,
         u"-bsf:v"_s, u"filter_units=pass_types=%1,trace_headers"_s.arg(types), u"-f"_s, u"null"_s, u"-"_s},
         cancel, ToolOutput::Diagnostics));

    const QRegularExpression constrained(uR"(\b(?:fixed_frame_rate_flag|.*hrd_parameters_present_flag|.*poc_proportional_to_timing_flag|pic_struct_present_flag|frame_field_info_present_flag|field_seq_flag)\s+[01]+\s+=\s+1\b)"_s);
    require(trace.contains(u"Sequence Parameter Set"_s) && !constrained.match(trace).hasMatch(),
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
}

bool withinDecoderLevel(const Stream &video, TimeBase sourceRate, TimeBase rate, bool avc, qint64 largestPacket)
{
    // Cap the first release at an effective 120 fps and a conservative
    // 12 Mbit/s even if the bitstream declares more decoder headroom.
    const Wide frequency = rate.numerator;
    const Wide scale = rate.denominator;
    if (frequency > 120 * scale || largestPacket * frequency * 8 > 12'000'000 * scale)
        return false;
    const auto level = video.parameters.value(u"level"_s).toInt();
    const auto width = video.parameters.value(u"coded_width"_s).toInt();
    const auto height = video.parameters.value(u"coded_height"_s).toInt();
    if (width <= 0 || height <= 0)
        return false;
    // Lower levels have been validated for slowing down. Acceleration still
    // requires at least level 4, where the existing speed-up limits apply.
    if (level < (avc ? 40 : 120) && frequency * sourceRate.denominator > Wide{sourceRate.numerator} * scale)
        return false;
    // MaxMBPS from H.264 Annex A and MaxLumaSr from H.265 Annex A.
    // AVC level_idc 11 can represent 1b. Use the lower limit for both.
    static const std::map<int, qint64> avcLimits{
        {9, 1485}, {10, 1485}, {11, 1485}, {12, 6000}, {13, 11880}, {20, 11880},
        {21, 19800}, {22, 20250}, {30, 40500}, {31, 108000}, {32, 216000},
        {40, 245760}, {41, 245760}, {42, 522240},
        {50, 589824}, {51, 983040}, {52, 2073600}, {60, 4177920}, {61, 8355840}, {62, 16711680}};
    static const std::map<int, qint64> hevcLimits{
        {30, 552960}, {60, 3686400}, {63, 7372800}, {90, 16588800}, {93, 33177600},
        {120, 66846720},
        {123, 133693440}, {150, 267386880}, {153, 534773760}, {156, 1069547520},
        {180, 1069547520}, {183, 2139095040}, {186, 4278190080}};
    const auto &limits = avc ? avcLimits : hevcLimits;
    const auto limit = limits.find(level);
    const Wide units = avc ? ((Wide{width} + 15) / 16) * ((Wide{height} + 15) / 16)
                           : Wide{width} * height;
    return limit != limits.end() && units * frequency <= limit->second * scale;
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

qint64 videoTimeNs(TimeBase base, Wide ticks)
{
    return rounded(ticks * base.numerator * 1'000'000'000, base.denominator);
}

qint64 videoClockUs(Wide nanoseconds)
{
    return rounded(nanoseconds, 1000);
}

qint64 presentationOffsetUs(const Media &media, const PlannedClip &clip, qint64 pts)
{
    const auto ticks = Wide{pts} - clip.clip.inPts;
    if (!clip.gridRate)
        return checkedTicks(Wide{micros(media.videoBase, pts)} - micros(media.videoBase, clip.clip.inPts),
                            u"relative video timestamp overflows"_s);
    const auto frame = frameNumber(*media.nominalRate, media.videoBase, ticks);
    return frameTime(*clip.gridRate, frame, 1'000'000);
}

qint64 decodeOffsetUs(const Media &media, const PlannedClip &clip, qsizetype ordinal)
{
    if (clip.gridRate)
        return frameTime(*clip.gridRate, ordinal, 1'000'000);
    const auto &first = media.videoPackets[static_cast<size_t>(clip.videoPackets.start)];
    const auto &packet = media.videoPackets[static_cast<size_t>(clip.videoPackets.start + ordinal)];
    require(first.dts && packet.dts,
            u"preserving native video timing requires valid decode timestamps"_s);
    return micros(media.videoBase, Wide{*packet.dts} - *first.dts);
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
        qint64 previousFrame = 0;
        for (size_t i = 1; i < points.size(); ++i) {
            const auto delta = Wide{points[i]} - points[i - 1];
            if (nearPeriod(rate, base, delta)) {
                ++regular;
            } else {
                const Wide actual = delta * base.numerator * rate.numerator * 4;
                const Wide expected = Wide{base.denominator} * rate.denominator;
                onlySmallDeviations &= actual >= 3 * expected && actual <= 5 * expected;
            }
            if (requireGrid) {
                const auto fromStart = Wide{points[i]} - points.front();
                const auto frame = frameNumber(rate, base, fromStart);
                if (frame <= previousFrame || !nearPeriod(rate, base, fromStart, frame))
                    return FrameTiming::Unknown;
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
        return gaps - regular <= std::max<size_t>(1, gaps / 200) && onlySmallDeviations &&
                tail > 0 && tail <= period + tick ? FrameTiming::Irregular : FrameTiming::Variable;
    };
    if (!media.nominalRate && points.size() >= 3) {
        if (reported) {
            media.timing = variableTiming(*reported, false);
            if (media.timing != FrameTiming::Unknown)
                media.nominalRate = reported;
        }
        if (!media.nominalRate) {
            // Some muxers give FFprobe only an average. Recover a standard
            // cadence when the complete presentation grid, including gaps,
            // independently identifies exactly one candidate.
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

    if (media.audio || media.timing != FrameTiming::Constant)
        return;
    FrameGrid grid{*media.nominalRate, 0, 0, {}};
    for (size_t i = 0; i < packets.size(); ++i) {
        const auto &packet = packets[i];
        const auto frame = frameNumber(grid.rate, base, Wide{*packet.pts} - points.front());
        grid.reorderFrames = std::max(grid.reorderFrames, static_cast<qint64>(i) - frame);
        bool validSize = false;
        const auto bytes = packet.size.toLongLong(&validSize);
        require(validSize && bytes > 0, u"video packet has no valid size"_s);
        grid.largestPacket = std::max(grid.largestPacket, bytes);
    }
    try {
        require(media.video.parameter(u"field_order"_s) == u"progressive"_s,
                u"retiming requires verified progressive video"_s);
        verifyCodecTiming(media, media.video.parameter(u"codec_name"_s) == u"h264"_s, cancel);
    } catch (const Error &error) {
        checkCancelled(cancel);
        grid.retimeUnavailable = QString::fromUtf8(error.what());
    }
    media.frameGrid = std::move(grid);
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
    require(media.timing != FrameTiming::Variable, mismatch + u"genuine VFR is supported at native speed only"_s);
    require(media.timing != FrameTiming::Irregular, mismatch + u"boundary timing irregularities are supported at native speed only"_s);
    require(media.frameGrid.has_value(), mismatch + u"retiming requires a verified constant frame rate"_s);
    require(media.frameGrid->retimeUnavailable.isEmpty(), mismatch + media.frameGrid->retimeUnavailable);
    const qint64 numerator = qint64{timelineFps.numerator} * source.denominator;
    const qint64 denominator = qint64{timelineFps.denominator} * source.numerator;
    require(Wide{numerator} * 2 >= denominator && numerator <= Wide{denominator} * 2,
            mismatch + u"the required speed is outside the validated 0.5× to 2× range"_s);
    require(withinDecoderLevel(media.video, source, timelineFps, media.video.parameter(u"codec_name"_s) == u"h264"_s,
                               media.frameGrid->largestPacket),
            mismatch + u"the required speed exceeds the verified video decoder throughput limit"_s);
    const auto divisor = std::gcd(numerator, denominator);
    return {numerator / divisor, denominator / divisor};
}

} // namespace detail
} // namespace spoolcut
