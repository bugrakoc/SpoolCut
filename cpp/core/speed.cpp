// SPDX-License-Identifier: GPL-3.0-only
#include "detail.h"

#include <algorithm>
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
    }
    try {
        inspectVideoHeaders(media, timing, cancel);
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
    const qint64 numerator = qint64{timelineFps.numerator} * source.denominator;
    const qint64 denominator = qint64{timelineFps.denominator} * source.numerator;
    require(Wide{numerator} * 5 >= Wide{denominator} * 2 && numerator <= Wide{denominator} * 2,
            mismatch + u"the required speed %1/%2 is outside the validated 0.4× to 2× range"_s
                           .arg(numerator).arg(denominator));
    require(media.videoTiming.has_value(), mismatch + u"retiming requires verified packet timing"_s);
    require(media.videoTiming->headers.has_value(), mismatch + media.videoTiming->retimeUnavailable);
    const auto divisor = std::gcd(numerator, denominator);
    return {numerator / divisor, denominator / divisor};
}

} // namespace detail
} // namespace spoolcut
