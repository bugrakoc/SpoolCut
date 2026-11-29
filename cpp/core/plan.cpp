// SPDX-License-Identifier: GPL-3.0-only
#include "detail.h"

#include <algorithm>

using namespace Qt::StringLiterals;

namespace spoolcut::detail {

void checkCompatibility(const Stream &reference, const Stream &other)
{
    // Different source time bases do not change the decoder or presentation parameters.
    const auto codec = reference.parameter(u"codec_name"_s);
    const auto otherCodec = other.parameter(u"codec_name"_s);
    const auto label = [&](const QString &value) {
        return other.type == u"audio"_s ? audioCodecLabel(value) : value.toUpper();
    };
    require(codec == otherCodec, u"%1 streams differ in codec (%2 and %3)"_s.arg(other.type, label(codec), label(otherCodec)));
    auto fields = reference.parameters.keys();
    fields += other.parameters.keys();
    for (const auto &field : fields) {
        // Import has already validated the permitted codec tags for this demuxer.
        if (field == u"codec_tag_string"_s)
            continue;
        if (field == u"extradata"_s &&
            sameConfiguration(codec, reference.parameters.value(field).toString(), other.parameters.value(field).toString()))
            continue;
        if (reference.parameters.value(field) != other.parameters.value(field)) {
            const auto name = field == u"extradata"_s ? u"decoder configuration"_s : field;
            throw Error(u"%1 streams differ in %2"_s.arg(other.type, name));
        }
    }
}

namespace {

PacketRange planAudio(const Media &media, const Clip &clip)
{
    if (!media.audioSamplePts.empty()) {
        const auto &samples = media.audioSamplePts;
        const TimeBase base{1, media.audioRate};
        const auto start = std::partition_point(samples.begin(), std::prev(samples.end()), [&](qint64 pts) {
            return compare(base, pts, media.videoBase, clip.inPts) < 0;
        });
        const auto end = std::partition_point(samples.begin(), std::prev(samples.end()), [&](qint64 pts) {
            return compare(base, Wide{pts} + 1024, media.videoBase, clip.outPts) <= 0;
        });
        require(end > start, u"clip contains no complete AAC frame"_s);
        require(compare(base, Wide{*start} - 1024, media.videoBase, clip.inPts) <= 0 &&
                    compare(base, Wide{*end} + 1024, media.videoBase, clip.outPts) >= 0,
                u"selected audio does not cover the clip within one AAC frame"_s);
        const auto first = start - samples.begin();
        const auto last = end - samples.begin();
        require(std::all_of(media.audioPackets.begin() + first, media.audioPackets.begin() + last,
                            [](const Packet &packet) { return packet.usable; }),
                u"selected audio contains discard flags, corrupt packets, or packet side data"_s);
        return {first, last};
    }
    const auto &packets = media.audioPackets;
    const auto compareAudio = [&](Wide a, qint64 v) { return compare(media.audioBase, a, media.videoBase, v); };
    const Wide frame = media.audioFrameTicks;
    const auto start = std::partition_point(packets.begin(), packets.end(), [&](const Packet &packet) {
        return compareAudio(*packet.pts, clip.inPts) < 0;
    });
    const auto end = std::partition_point(packets.begin(), packets.end(), [&](const Packet &packet) {
        return compareAudio(Wide{*packet.pts} + frame, clip.outPts) <= 0;
    });
    require(end > start, u"clip contains no complete AAC frame"_s);
    Wide nextPts = *start->pts;
    require(compareAudio(nextPts - frame, clip.inPts) <= 0,
            u"audio starts more than one AAC frame after in_pts"_s);
    for (auto packet = start; packet != end; ++packet) {
        require(packet->usable && packet->duration == media.audioFrameTicks && *packet->pts == nextPts,
                u"selected audio contains a gap, a partial AAC frame, or packet side data"_s);
        nextPts += frame;
    }
    require(compareAudio(nextPts + frame, clip.outPts) >= 0,
            u"audio ends more than one AAC frame before out_pts"_s);
    return {start - packets.begin(), end - packets.begin()};
}

std::pair<PacketRange, PcmRange> planPcm(const Media &media, const Clip &clip)
{
    const auto &samples = media.audioSamplePts;
    const auto in = nearestSample(media.videoBase, clip.inPts, media.audioRate);
    const auto out = nearestSample(media.videoBase, clip.outPts, media.audioRate);
    require(in >= samples.front() && out <= samples.back() && out > in,
            u"24-bit PCM does not cover the selected video interval"_s);
    const auto first = std::prev(std::upper_bound(samples.begin(), samples.end(), in));
    const auto end = std::lower_bound(first, samples.end(), out);
    const auto startPacket = first - samples.begin();
    const auto endPacket = end - samples.begin();
    require(std::all_of(media.audioPackets.begin() + startPacket, media.audioPackets.begin() + endPacket,
                        [](const Packet &packet) { return packet.usable; }),
            u"selected PCM contains discard flags, corrupt packets, or packet side data"_s);
    return {{startPacket, endPacket}, {in - samples.front(), out - in, in - *first}};
}

} // namespace

PlannedClip planClip(const Media &media, const Clip &clip, qint64 timelineStart)
{
    require(clip.inPts < clip.outPts, u"in_pts must be less than out_pts"_s);
    const auto begin = media.cuts.find(clip.inPts);
    require(begin != media.cuts.end(),
            u"in_pts %1 is not a safe IDR boundary. Run inspect for available points"_s.arg(clip.inPts));
    const auto start = begin->second;
    qsizetype end = static_cast<qsizetype>(media.videoPackets.size());
    if (clip.outPts != media.videoEndPts) {
        const auto boundary = media.cuts.find(clip.outPts);
        require(boundary != media.cuts.end(),
                u"out_pts %1 is not a safe IDR boundary or video end. Run inspect for available points"_s.arg(clip.outPts));
        end = boundary->second;
    }

    require(start < end, u"empty video range"_s);
    const auto first = media.videoPackets.begin() + start;
    const auto last = media.videoPackets.begin() + end;
    require(std::all_of(first, last, [](const Packet &packet) { return packet.usable; }),
            u"selected video contains discard flags, corrupt packets, or packet side data"_s);
    const auto finalFrame = std::max_element(first, last, [](const Packet &a, const Packet &b) {
        return a.pts < b.pts;
    });
    const auto tailDelta = Wide{*finalFrame->pts} + finalFrame->duration.value_or(0) - clip.outPts;
    const auto tolerance = media.demuxer == u"matroska"_s ? 1 : 0;
    require(finalFrame->duration && *finalFrame->duration > 0 && tailDelta >= -tolerance && tailDelta <= tolerance,
            u"the final frame does not end at out_pts"_s);
    const auto duration = micros(media.videoBase, Wide{clip.outPts} - clip.inPts);
    require(duration > 0, u"clip is shorter than one microsecond"_s);
    if (media.pcmBlockSize != 0) {
        const auto [packets, samples] = planPcm(media, clip);
        return {clip, timelineStart, duration, {start, end}, packets, samples};
    }
    return {clip, timelineStart, duration, {start, end}, planAudio(media, clip), {}};
}

qint64 nearestSample(TimeBase base, Wide ticks, int rate)
{
    const Wide scaled = ticks * base.numerator * rate;
    const Wide adjustment = scaled < 0 ? -base.denominator / 2 : base.denominator / 2;
    return checkedTicks((scaled + adjustment) / base.denominator, u"audio sample timestamp overflows"_s);
}

Prepared prepare(const Project &project, const QString &root, const Cancel &cancel, bool hashPackets)
{
    require(!project.clips.empty(), u"project has no clips"_s);
    Prepared result{{{}, 0}, {}};
    result.plan.clips.reserve(project.clips.size());
    qint64 pcmSamples = 0;
    for (const auto &clip : project.clips) {
        checkCancelled(cancel);
        const auto planned = context(u"clip %1 (%2)"_s.arg(result.plan.clips.size() + 1).arg(clip.source), [&] {
            auto source = result.sources.find(clip.source);
            if (source == result.sources.end()) {
                const auto location = project.sources.find(clip.source);
                require(location != project.sources.end(), u"unknown source"_s);
                const auto path = rootedPath(root, location->second);
                auto media = context(u"inspecting %1"_s.arg(path), [&] { return Media::open(path, cancel, hashPackets); });
                if (!result.plan.clips.empty()) {
                    const auto &reference = result.sources.at(result.plan.clips.front().clip.source);
                    checkCompatibility(reference.audio, media.audio);
                    checkCompatibility(reference.video, media.video);
                }
                source = result.sources.emplace(clip.source, std::move(media)).first;
            }
            return planClip(source->second, clip, result.plan.durationUs);
        });
        if (planned.pcm) {
            const auto rate = result.sources.at(clip.source).audioRate;
            require(pcmSamples == nearestSample({1, 1'000'000}, planned.timelineStartUs, rate),
                    u"PCM join would introduce a sample gap or overlap. Choose a different cut point."_s);
            pcmSamples = checkedTicks(Wide{pcmSamples} + planned.pcm->sampleCount, u"PCM sample count overflows"_s);
        }
        result.plan.durationUs = checkedTicks(Wide{result.plan.durationUs} + planned.durationUs,
                                              u"timeline duration overflows"_s);
        result.plan.clips.push_back(planned);
    }
    return result;
}

} // namespace spoolcut::detail

namespace spoolcut {

ExportPlan plan(const Project &project, const QString &root, const Cancel &cancel)
{
    return detail::prepare(project, root, cancel).plan;
}

} // namespace spoolcut
