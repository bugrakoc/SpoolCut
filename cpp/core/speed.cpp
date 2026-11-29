// SPDX-License-Identifier: GPL-3.0-only
#include "detail.h"

#include <QRegularExpression>

#include <algorithm>
#include <map>

using namespace Qt::StringLiterals;

namespace spoolcut {

double multiplier(PlaybackSpeed speed)
{
    return static_cast<double>(speed) / 100.0;
}

namespace detail {
namespace {

qint64 rounded(Wide numerator, Wide denominator)
{
    return checkedTicks((numerator + (numerator < 0 ? -denominator : denominator) / 2) / denominator,
                        u"video playback clock overflows"_s);
}

TimeBase nominalRate(TimeBase reported, TimeBase base, size_t frames)
{
    // MOV can derive a ratio from a track duration rounded by one tick.
    // Matroska's nanosecond default duration also approximates NTSC rates.
    const auto integer = rounded(reported.numerator, reported.denominator);
    if (integer < 1 || integer > 120)
        return reported;
    const auto value = static_cast<int>(integer);
    const TimeBase whole{value, 1};
    const TimeBase fractional{value * 1000, 1001};
    const auto difference = [&](TimeBase candidate) {
        const Wide delta = Wide{candidate.denominator} * reported.numerator -
                           Wide{candidate.numerator} * reported.denominator;
        return delta < 0 ? -delta : delta;
    };
    const auto nearest = difference(whole) * fractional.numerator <= difference(fractional) * whole.numerator
        ? whole : fractional;
    if (difference(nearest) * frames * base.denominator <=
        Wide{nearest.numerator} * reported.numerator * base.numerator)
        return nearest;
    return reported;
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

bool doubleSpeedWithinLevel(const Stream &video, TimeBase rate, bool avc, qint64 largestPacket)
{
    // Cap the first release at an effective 120 fps and a conservative
    // 12 Mbit/s even if the bitstream declares more decoder headroom.
    const Wide frequency = Wide{rate.numerator} * 2;
    const Wide scale = rate.denominator;
    if (frequency > 120 * scale || largestPacket * frequency * 8 > 12'000'000 * scale)
        return false;
    const auto level = video.parameters.value(u"level"_s).toInt();
    const auto width = video.parameters.value(u"coded_width"_s).toInt();
    const auto height = video.parameters.value(u"coded_height"_s).toInt();
    if (width <= 0 || height <= 0 || level < (avc ? 40 : 120))
        return false;
    // AVC MaxMBPS and HEVC MaxLumaSr for the declared level.
    static const std::map<int, qint64> avcLimits{
        {40, 245760}, {41, 245760}, {42, 522240},
        {50, 589824}, {51, 983040}, {52, 2073600}, {60, 4177920}, {61, 8355840}, {62, 16711680}};
    static const std::map<int, qint64> hevcLimits{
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

qint64 frameTime(TimeBase rate, Wide frames, PlaybackSpeed speed, qint64 ticksPerSecond)
{
    return rounded(frames * rate.denominator * 100 * ticksPerSecond,
                   Wide{rate.numerator} * static_cast<int>(speed));
}

qint64 frameNumber(TimeBase rate, TimeBase source, Wide ticks)
{
    return rounded(ticks * source.numerator * rate.numerator, Wide{source.denominator} * rate.denominator);
}

qint64 videoClockUs(Wide nanoseconds)
{
    return rounded(nanoseconds, 1000);
}

FrameGrid verifyFrameGrid(const Media &media, const Cancel &cancel)
{
    const bool avc = media.video.parameter(u"codec_name"_s) == u"h264"_s;
    require(media.video.parameters.value(u"field_order"_s).toString() == u"progressive"_s,
            u"video-only editing requires progressive video"_s);
    const auto &packets = media.videoPackets;
    const auto rate = nominalRate(parseTimeBase(media.video.averageFrameRate), media.videoBase, packets.size());
    require(Wide{rate.numerator} <= Wide{120} * rate.denominator &&
                compare(media.videoBase, 1, {1, 1000}, 1) <= 0,
            u"video-only editing requires a frame rate up to 120 fps and millisecond or finer timestamps"_s);
    const auto first = *std::min_element(packets.begin(), packets.end(),
                         [](const auto &a, const auto &b) { return a.pts < b.pts; })->pts;
    std::vector<bool> presented(packets.size());
    qint64 reorder = 0;
    qint64 largestPacket = 0;
    const auto onGrid = [&](qint64 pts, Wide frame) {
        const Wide actual = (Wide{pts} - first) * media.videoBase.numerator * rate.numerator;
        const Wide expected = frame * media.videoBase.denominator * rate.denominator;
        const Wide tick = Wide{media.videoBase.numerator} * rate.numerator;
        return actual >= expected - tick && actual <= expected + tick;
    };
    for (size_t i = 0; i < packets.size(); ++i) {
        checkCancelled(cancel);
        const auto &packet = packets[i];
        const auto frame = frameNumber(rate, media.videoBase, Wide{*packet.pts} - first);
        require(frame >= 0 && static_cast<size_t>(frame) < presented.size() &&
                    !presented[static_cast<size_t>(frame)] && onGrid(*packet.pts, frame),
                u"video-only editing requires a verified constant frame rate"_s);
        presented[static_cast<size_t>(frame)] = true;
        reorder = std::max(reorder, static_cast<qint64>(i) - frame);
        bool validSize = false;
        const auto bytes = packet.size.toLongLong(&validSize);
        require(validSize && bytes > 0, u"video packet has no valid size"_s);
        largestPacket = std::max(largestPacket, bytes);
    }
    require(onGrid(media.videoEndPts, packets.size()), u"video-only editing requires a whole final frame"_s);
    verifyCodecTiming(media, avc, cancel);
    return {rate, reorder, doubleSpeedWithinLevel(media.video, rate, avc, largestPacket)};
}

} // namespace detail
} // namespace spoolcut
