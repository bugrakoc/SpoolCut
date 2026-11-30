// SPDX-License-Identifier: GPL-3.0-only
#include "detail.h"

#include <QCryptographicHash>
#include <QDir>
#include <QFileInfo>
#include <QJsonArray>
#include <QRegularExpression>
#include <QTemporaryDir>

#include <algorithm>
#include <set>
#include <span>

using namespace Qt::StringLiterals;

namespace spoolcut {
namespace {

using namespace detail;

constexpr auto stagingVideoTimescale = 1'000'000;

const QStringList ffmpegOptions{u"-nostdin"_s, u"-hide_banner"_s, u"-loglevel"_s, u"warning"_s,
                               u"-xerror"_s, u"-n"_s};

void copyOutput(QStringList &args, const QString &format, const QString &path)
{
    args << u"-c"_s << u"copy"_s << u"-map_metadata"_s << u"-1"_s << u"-map_chapters"_s << u"-1"_s
         << u"-avoid_negative_ts"_s << u"disabled"_s << u"-f"_s << format << mediaPath(path);
}

QString selectPackets(const PacketRange &range)
{
    return u"noise=drop=lt(n\\,%1)+gte(n\\,%2)"_s.arg(range.start).arg(range.end);
}

void copySourcePackets(const Media &media, const QStringList &args, const Cancel &cancel,
                       bool setsAacFrameDuration = false)
{
    const auto diagnostics = runTool(u"ffmpeg"_s, args, cancel, ToolOutput::Diagnostics);
    if (diagnostics.isEmpty())
        return;
    static const QRegularExpression coverArtWarning(
        uR"(\A\[(?:in#0|mov,mp4,m4a,3gp,3g2,mj2) @ [^\]\r\n]+\] stream 0, timescale not set\z)"_s);
    static const QRegularExpression aacFrameSizeWarning(
        uR"(\A\[mp4 @ [^\]\r\n]+\] track 1: codec frame size is not set\z)"_s);
    const auto message = QString::fromUtf8(diagnostics);
    bool coverArt = false;
    for (const auto &line : message.split(QLatin1Char('\n'))) {
        const auto warning = line.trimmed();
        // The staging filter sets the frame duration even when FFmpeg
        // cannot infer the frame size from the fragmented source header.
        if (setsAacFrameDuration && aacFrameSizeWarning.match(warning).hasMatch())
            continue;
        require(media.demuxer == u"mov"_s && coverArtWarning.match(warning).hasMatch(),
                message.first(std::min<qsizetype>(message.size(), 16'384)));
        coverArt = true;
    }
    if (coverArt)
        verifyMovCoverArtClocks(media.path);
}

void writePcm(const Media &media, const PlannedClip &clip, const QString &path,
              QCryptographicHash &expected, const Cancel &cancel)
{
    const auto extracted = path + u".packets"_s;
    auto args = ffmpegOptions;
    args << u"-guess_layout_max"_s << u"0"_s
         << u"-protocol_whitelist"_s << u"file"_s << u"-f"_s << media.demuxer
         << u"-i"_s << mediaPath(media.path) << u"-map"_s << u"0:%1"_s.arg(media.audio->index)
         << u"-bsf:a"_s << selectPackets(clip.audioPackets);
    copyOutput(args, u"s24le"_s, extracted);
    copySourcePackets(media, args, cancel);

    QFile input(extracted);
    QFile output(path);
    const bool inputOpened = input.open(QIODevice::ReadOnly);
    require(inputOpened, input.errorString());
    const bool outputOpened = output.open(QIODevice::WriteOnly | QIODevice::NewOnly);
    require(outputOpened, output.errorString());
    const auto bytesPerSample = media.pcmBlockSize;
    const auto &slice = *clip.pcm;
    qint64 skip = slice.skipSamplesInFirstPacket * bytesPerSample;
    auto remaining = checkedTicks(Wide{slice.sampleCount} * bytesPerSample, u"PCM slice is too long"_s);
    for (auto i = clip.audioPackets.start; i < clip.audioPackets.end; ++i) {
        checkCancelled(cancel);
        const auto &packet = media.audioPackets[static_cast<size_t>(i)];
        const auto size = packet.size.toLongLong();
        const auto payload = input.read(size);
        require(payload.size() == size &&
                    packet.dataHash == u"SHA256:"_s + QString::fromLatin1(
                        QCryptographicHash::hash(payload, QCryptographicHash::Sha256).toHex()),
                u"extracted PCM packet payload changed"_s);
        const auto count = std::min(size - skip, remaining);
        require(output.write(payload.constData() + skip, count) == count, output.errorString());
        expected.addData(QByteArrayView(payload.constData() + skip, count));
        remaining -= count;
        skip = 0;
    }
    require(remaining == 0 && input.atEnd(), u"extracted PCM sample count changed"_s);
    const bool flushed = output.flush();
    require(flushed, output.errorString());
    input.close();
    require(input.remove(), input.errorString());
}

QString videoTimestamps(const Media &media, const PlannedClip &clip, qint64 delay, bool prescale)
{
    QString filter;
    if (clip.gridRate) {
        const auto rate = *clip.gridRate;
        const auto source = *media.nominalRate;
        const auto period = u"(%1*1000000/%2)"_s.arg(rate.denominator).arg(rate.numerator);
        filter = u",setts=pts=round((PTS-STARTPTS)*TB*%1/%2)*%3:dts=N*%3-%4:"
                  "duration=%3:time_base=1/1000000"_s
            .arg(source.numerator).arg(source.denominator).arg(period).arg(delay);
    } else {
        const auto scale = u"(TB*1000000*%1/%2)"_s.arg(clip.speed.denominator).arg(clip.speed.numerator);
        filter = u",setts=pts=(PTS-STARTPTS)*%1:dts=(DTS-STARTDTS)*%1-%2:"
                  "duration=DURATION*%1:time_base=1/1000000"_s.arg(scale).arg(delay);
    }
    if (prescale)
        filter += u":prescale=1"_s;
    return filter;
}

QString aacTimestamps(const Media &media, const PlannedClip &clip, bool prescale)
{
    const auto &samples = media.audioSamplePts;
    const auto first = static_cast<size_t>(clip.audioPackets.start);
    const auto origin = nearestSample(media.videoBase, clip.clip.inPts, media.audioRate);
    auto pts = u"%1+N*1024"_s.arg(checkedTicks(Wide{samples[first]} - origin, u"AAC offset overflows"_s));
    for (auto i = first + 1; i < static_cast<size_t>(clip.audioPackets.end); ++i) {
        const auto gap = Wide{samples[i]} - samples[i - 1] - 1024;
        if (gap > 0)
            pts += u"+gte(N\\,%1)*%2"_s.arg(i - first).arg(checkedTicks(gap, u"AAC gap overflows"_s));
    }
    return u",setts=ts=%1:duration=1024:time_base=1/%2%3"_s.arg(pts).arg(media.audioRate)
        .arg(prescale ? u":prescale=1"_s : QString{});
}

void writeClip(const Media &media, const PlannedClip &clip, const QString &output,
               QCryptographicHash &pcmHash, bool settsPrescale, qint64 videoDelay, const Cancel &cancel)
{
    const auto offset = media.audio ? micros(media.videoBase, -Wide{clip.clip.inPts}) : 0;
    auto args = ffmpegOptions;
    // Select by demuxed packet ordinal. Timestamp seeking can choose other packets.
    args << u"-copyts"_s << u"-itsoffset"_s << ffmpegTime(offset)
         << u"-guess_layout_max"_s << u"0"_s << u"-protocol_whitelist"_s << u"file"_s << u"-f"_s << media.demuxer << u"-i"_s << mediaPath(media.path);
    const auto pcmPath = output + u".pcm"_s;
    if (clip.pcm) {
        writePcm(media, clip, pcmPath, pcmHash, cancel);
        // The raw demuxer reports its byte-derived duration at warning level.
        // Timestamp, sample count and payload are checked independently.
        args << u"-loglevel"_s << u"error"_s << u"-protocol_whitelist"_s << u"file"_s << u"-f"_s << u"s24le"_s
             << u"-ar"_s << QString::number(media.audioRate)
             << u"-ch_layout"_s << media.audio->parameter(u"channel_layout"_s)
             << u"-i"_s << mediaPath(pcmPath);
    }
    args << u"-map"_s << u"0:%1"_s.arg(media.video.index)
         << u"-tag:v"_s << (media.video.parameter(u"codec_name"_s) == u"h264"_s ? u"avc1"_s : u"hvc1"_s);
    auto videoFilter = selectPackets(clip.videoPackets);
    if (!media.audio)
        videoFilter += videoTimestamps(media, clip, videoDelay, settsPrescale);
    args << u"-bsf:v"_s << videoFilter;
    if (media.audio) {
        args << u"-map"_s << (clip.pcm ? u"1:a:0"_s : u"0:%1"_s.arg(media.audio->index));
        if (!clip.pcm)
            args << u"-bsf:a"_s << (selectPackets(clip.audioPackets) + aacTimestamps(media, clip, settsPrescale));
    }

    // Fragmentation preserves AAC timing without source priming or inferred
    // padding. A shared video timescale allows concat across source time bases.
    args << u"-movflags"_s << u"+frag_keyframe+delay_moov+default_base_moof"_s << u"-use_editlist"_s << u"1"_s
         << u"-movie_timescale"_s << u"1000000"_s << u"-video_track_timescale"_s << QString::number(stagingVideoTimescale);
    copyOutput(args, clip.pcm ? u"mov"_s : u"mp4"_s, output);
    copySourcePackets(media, args, cancel, media.audio.has_value() && !clip.pcm);
    if (clip.pcm) {
        QFile pcm(pcmPath);
        require(pcm.remove(), pcm.errorString());
    }
}

void verifyPackets(const std::vector<Packet> &source, PacketRange range, TimeBase base,
                   qint64 sourceStart, qint64 timelineStart, const std::vector<const Packet *> &output,
                   size_t &offset, const QString &label, TimeBase outputBase, qint64 tolerance,
                   const std::vector<qint64> &samplePts = {}, const Media *video = nullptr,
                   const PlannedClip *clip = nullptr)
{
    const auto selected = std::span(source).subspan(static_cast<size_t>(range.start),
                                                     static_cast<size_t>(range.end - range.start));
    auto sourceOrdinal = static_cast<size_t>(range.start);
    for (const auto &packet : selected) {
        require(offset < output.size(), u"missing %1 packet"_s.arg(label));
        const auto &actual = *output[offset++];
        require(actual.pts.has_value(), u"output packet has no PTS"_s);
        const auto pts = samplePts.empty() ? *packet.pts : samplePts[sourceOrdinal];
        ++sourceOrdinal;
        const auto relative = video
            ? presentationOffsetUs(*video, *clip, pts)
            : checkedTicks(Wide{micros(base, pts)} - sourceStart, u"relative output timestamp overflows"_s);
        const auto expected = Wide{relative} + timelineStart;
        const auto actualUs = micros(outputBase, *actual.pts);
        const auto delta = expected - actualUs;
        if (delta < -tolerance || delta > tolerance)
            throw Error(u"%1 timestamp changed (expected %2 µs, got %3 µs)"_s.arg(label)
                .arg(checkedTicks(expected, u"expected output timestamp overflows"_s)).arg(actualUs));
        require(actual.usable && actual.size == packet.size && actual.key == packet.key,
                u"%1 packet framing changed"_s.arg(label));
        require(!packet.dataHash.isEmpty() && actual.dataHash == packet.dataHash,
                u"%1 packet payload changed"_s.arg(label));
    }
}

QString verifyStreams(const QString &path, const Prepared &prepared, const QString &muxer,
                      const Cancel &cancel, std::array<TimeBase, 2> &timeBases, qint64 &durationUs)
{
    const bool matroska = muxer == u"matroska"_s;
    const auto info = probe(path, matroska ? muxer : u"mov"_s, {u"-show_format"_s, u"-show_streams"_s, u"-show_data"_s},
                            u"format=duration:stream=codec_type,codec_name,codec_tag_string,extradata,time_base,sample_rate,channels,channel_layout:stream_disposition=default"_s, cancel);
    const auto streams = info.value(u"streams"_s).toArray();
    const auto &reference = prepared.sources.at(prepared.plan.clips.front().clip.source);
    require(streams.size() == (reference.audio ? 2 : 1), u"output has an unexpected stream layout"_s);
    const std::array<const Stream *, 2> expected{&reference.video, reference.audio ? &*reference.audio : nullptr};
    for (size_t i = 0; i < static_cast<size_t>(streams.size()); ++i) {
        const auto actual = streams[static_cast<qsizetype>(i)].toObject();
        timeBases[i] = parseTimeBase(actual.value(u"time_base"_s).toString());
        const auto &source = *expected[i];
        const auto codecName = actual.value(u"codec_name"_s).toString();
        require(actual.value(u"codec_type"_s).toString() == source.type && codecName == source.parameter(u"codec_name"_s),
                u"output %1 codec changed"_s.arg(source.type));
        require(actual.value(u"disposition"_s).toObject().value(u"default"_s).toInt() == 1,
                u"output %1 track is not default"_s.arg(source.type));
        const auto outputConfig = actual.value(u"extradata"_s);
        const bool matches = i == 0 && prepared.videoLimits
            ? sameConfiguration(codecName, decodeExtradata(outputConfig.toString()),
                                videoConfiguration(reference, *prepared.videoLimits))
            : sameConfiguration(codecName, outputConfig.toString(), source.parameter(u"extradata"_s));
        require(matches, u"output %1 decoder configuration changed"_s.arg(source.type));
        if (!matroska && source.type == u"video"_s)
            verifyIsoVideoTag(codecName, actual.value(u"codec_tag_string"_s).toString(), outputConfig.toString());
        if (source.type == u"audio"_s) {
            for (const auto &field : {u"sample_rate"_s, u"channels"_s})
                require(actual.value(field) == source.parameters.value(field), u"output audio %1 changed"_s.arg(field));
            const auto layout = actual.value(u"channel_layout"_s).toString();
            require((codecName == u"pcm_s24le"_s && muxer == u"matroska"_s && layout.isEmpty()) ||
                        layout == source.parameter(u"channel_layout"_s), u"output audio channel layout changed"_s);
        }
    }

    const auto duration = info.value(u"format"_s).toObject().value(u"duration"_s).toString();
    const auto parts = duration.split(QLatin1Char('.'));
    require(parts.size() == 2 && parts[1].size() == 6, u"invalid output duration precision"_s);
    bool secondsOk = false;
    bool fractionOk = false;
    const auto seconds = parts[0].toLongLong(&secondsOk);
    const auto fraction = parts[1].toUInt(&fractionOk);
    require(secondsOk && fractionOk && seconds >= 0, u"invalid output duration"_s);
    durationUs = checkedTicks(Wide{seconds} * 1'000'000 + fraction, u"output duration overflows"_s);
    const auto difference = Wide{durationUs} - prepared.plan.durationUs;
    const auto tolerance = reference.audio ? 2000 : muxer == u"matroska"_s ? 1000 : 25;
    if (difference < -tolerance || difference > tolerance)
        return u"output duration is %1 s, expected %2 µs"_s.arg(duration).arg(prepared.plan.durationUs);
    return {};
}

QString verify(const QString &path, const Prepared &prepared, const QString &muxer,
               QByteArrayView pcmHash, qint64 videoDelay, const Cancel &cancel)
{
    std::array<TimeBase, 2> bases{};
    qint64 durationUs = 0;
    const auto durationError = verifyStreams(path, prepared, muxer, cancel, bases, durationUs);
    const bool matroska = muxer == u"matroska"_s;
    const auto packets = readPackets(path, matroska ? muxer : u"mov"_s, cancel, true);
    std::array<std::vector<const Packet *>, 2> streams;
    for (const auto &packet : packets) {
        require(packet.streamIndex < 2, u"unexpected output stream"_s);
        streams[static_cast<size_t>(packet.streamIndex)].push_back(&packet);
    }
    size_t videoOffset = 0;
    size_t audioOffset = 0;
    const auto &clips = prepared.plan.clips;
    const auto &reference = prepared.sources.at(clips.front().clip.source);
    std::optional<qint64> previousDts;
    std::set<qint64> videoPresentationTimes;
    for (size_t i = 0; i < clips.size(); ++i) {
        checkCancelled(cancel);
        const auto &clip = clips[i];
        const auto &source = prepared.sources.at(clip.clip.source);
        const auto start = micros(source.videoBase, clip.clip.inPts);
        context(u"clip %1"_s.arg(i + 1), [&] {
            const auto beginning = videoOffset;
            verifyPackets(source.videoPackets, clip.videoPackets, source.videoBase, start,
                          clip.timelineStartUs, streams[0], videoOffset, u"video"_s, bases[0],
                          matroska ? 1001 : micros(bases[0], 1) + 2, {},
                          &source, &clip);
            if (!source.audio) {
                for (auto ordinal = beginning; ordinal < videoOffset; ++ordinal) {
                    const auto &packet = *streams[0][ordinal];
                    require(videoPresentationTimes.insert(*packet.pts).second,
                            u"output video timestamps collide at container precision"_s);
                    if (!packet.dts) {
                        require(matroska && !previousDts, u"output video lost a decode timestamp"_s);
                        continue;
                    }
                    require(*packet.dts <= *packet.pts && (!previousDts || *previousDts < *packet.dts),
                            u"output video decode timestamps are inconsistent"_s);
                    previousDts = packet.dts;
                    if (!matroska) {
                        const auto relative = decodeOffsetUs(source, clip, static_cast<qsizetype>(ordinal - beginning));
                        const auto delta = Wide{clip.timelineStartUs} + relative - videoDelay - micros(bases[0], *packet.dts);
                        const auto tolerance = micros(bases[0], 1) + 2;
                        require(delta >= -tolerance && delta <= tolerance, u"output video decode clock changed"_s);
                    }
                }
            }
            if (source.audio && !clip.pcm) {
                const TimeBase audioBase{1, source.audioRate};
                verifyPackets(source.audioPackets, clip.audioPackets, audioBase, start,
                              clip.timelineStartUs, streams[1], audioOffset, u"audio"_s, bases[1],
                              matroska ? 1001 : micros(bases[1], 2), source.audioSamplePts);
            }
        });
    }
    require(videoOffset == streams[0].size(), u"unexpected extra output video packets"_s);
    if (durationError.isEmpty())
        verifyExportVideoLoad(prepared, streams[0], bases[0], matroska, durationUs, cancel);
    if (!reference.audio && durationError.isEmpty()) {
        const auto &clip = clips.back();
        const auto &source = prepared.sources.at(clip.clip.source);
        const auto count = clip.videoPackets.end - clip.videoPackets.start;
        const auto from = source.videoPackets.begin() + clip.videoPackets.start;
        const auto last = std::max_element(from, from + count, [](const auto &a, const auto &b) {
            return a.pts < b.pts;
        });
        const auto outputOrdinal = videoOffset - static_cast<size_t>(count) + static_cast<size_t>(last - from);
        const auto tail = Wide{durationUs} - micros(bases[0], *streams[0][outputOrdinal]->pts);
        const auto expected = clip.durationUs - presentationOffsetUs(source, clip, *last->pts);
        const auto tolerance = matroska ? 1001 : micros(bases[0], 1) + 2;
        require(tail > 0 && tail - expected >= -tolerance && tail - expected <= tolerance,
                u"the last presented frame has an unexpected duration"_s);
    }
    if (!clips.front().pcm) {
        require(audioOffset == streams[1].size(), u"unexpected extra output audio packets"_s);
        if (!matroska && reference.audio) {
            const auto rate = reference.audioRate;
            const auto &lastAudio = *streams[1].back();
            // FFprobe can omit the last duration when there is no following
            // fragment timestamp. In that case check the muxer's sample table.
            bool fullFrame = false;
            if (lastAudio.duration) {
                fullFrame = compare(bases[1], *lastAudio.duration, {1, rate}, 1024) == 0;
            } else {
                const auto durations = aacFragmentDurations(path, rate, audioOffset, cancel);
                fullFrame = !durations.empty() && durations.back() == 1024;
            }
            require(fullFrame,
                    u"output trims the final AAC frame"_s);
        }
        return durationError;
    }
    const auto blockSize = reference.pcmBlockSize;
    const TimeBase sampleBase{1, reference.audioRate};
    Wide sampleCount = 0;
    for (const auto *packet : streams[1]) {
        checkCancelled(cancel);
        const auto bytes = packet->size.toLongLong();
        require(packet->usable && bytes > 0 && bytes % blockSize == 0 && packet->pts && packet->pts == packet->dts,
                u"invalid output PCM packet"_s);
        const auto delta = Wide{micros(sampleBase, sampleCount)} - micros(bases[1], *packet->pts);
        const auto tolerance = matroska ? 1001 : micros(bases[1], 1);
        require(delta >= -tolerance && delta <= tolerance, u"output PCM timestamps changed"_s);
        sampleCount += bytes / blockSize;
    }
    Wide expectedCount = 0;
    for (const auto &clip : clips)
        expectedCount += clip.pcm->sampleCount;
    require(sampleCount == expectedCount, u"output PCM sample count changed"_s);

    const auto hash = runTool(u"ffmpeg"_s,
        {u"-nostdin"_s, u"-v"_s, u"error"_s, u"-xerror"_s, u"-protocol_whitelist"_s, u"file"_s,
         u"-f"_s, matroska ? muxer : u"mov"_s, u"-i"_s, mediaPath(path), u"-map"_s, u"0:a:0"_s,
         u"-c"_s, u"copy"_s, u"-f"_s, u"hash"_s, u"-hash"_s, u"sha256"_s, u"-"_s}, cancel, ToolOutput::Standard);
    require(hash.trimmed() == "SHA256=" + QByteArray(pcmHash.data(), pcmHash.size()).toHex(),
            u"output PCM sample bytes changed"_s);
    return durationError;
}

QString finalVideoDuration(const Prepared &prepared)
{
    const auto &clips = prepared.plan.clips;
    const auto &lastClip = clips.back();
    const auto &packets = prepared.sources.at(lastClip.clip.source).videoPackets;
    const auto begin = packets.begin() + lastClip.videoPackets.start;
    const auto end = packets.begin() + lastClip.videoPackets.end;
    const auto lastFrame = std::max_element(begin, end, [](const Packet &left, const Packet &right) {
        return left.pts < right.pts;
    });
    Wide lastOrdinal = lastFrame - begin;
    for (auto clip = clips.begin(); clip != std::prev(clips.end()); ++clip)
        lastOrdinal += clip->videoPackets.end - clip->videoPackets.start;

    const auto &source = prepared.sources.at(lastClip.clip.source);
    if (!source.audio) {
        const auto count = lastClip.videoPackets.end - lastClip.videoPackets.start;
        const auto lastDecode = lastOrdinal - (lastFrame - begin) + count - 1;
        const auto tail = lastClip.durationUs - decodeOffsetUs(source, lastClip, count - 1);
        // The ISO muxer also uses the final decode-order packet duration.
        return u"setts=pts=PTS:dts=DTS:duration='if(eq(N,%1),max(0,%3-PTS),if(eq(N,%2),%4,min(DURATION,max(0,%3-PTS))))'"_s
            .arg(checkedTicks(lastOrdinal, u"video packet ordinal overflows"_s))
            .arg(checkedTicks(lastDecode, u"video packet ordinal overflows"_s))
            .arg(prepared.plan.durationUs).arg(tail);
    }

    // Fragmented MOV probing can infer a nominal duration for the tail.
    // The planner knows the last presented frame and the exclusive end.
    // Keep the staged microsecond PTS/DTS and payloads. Correct the final
    // frame's duration and cap any inferred video duration at the same end.
    return u"setts=pts=PTS:dts=DTS:duration='if(eq(N,%1),max(0,%2-PTS),min(DURATION,max(0,%2-PTS)))'"_s
        .arg(checkedTicks(lastOrdinal, u"video packet ordinal overflows"_s))
        .arg(prepared.plan.durationUs);
}

void appendClip(QFile &manifest, const QString &name, const QString &path, qint64 durationUs)
{
#ifdef Q_OS_WIN
    Q_UNUSED(name);
    // Do not give CreateProcess the potentially long staging directory as cwd.
    auto escaped = mediaPath(path);
    escaped.replace(QLatin1Char('\''), u"'\\''"_s);
    const auto file = u"file 'file:%1'\n"_s.arg(escaped);
#else
    Q_UNUSED(path);
    const auto file = u"file %1\n"_s.arg(name);
#endif
    const auto line = (file + u"duration %1\n"_s.arg(ffmpegTime(durationUs))).toUtf8();
    require(manifest.write(line) == line.size(), u"writing concat manifest"_s);
}

} // namespace

std::vector<ExportFormat> exportFormats(const MediaInfo &media, const Cancel &cancel)
{
    const auto muxers = QString::fromUtf8(runTool(u"ffmpeg"_s, {u"-hide_banner"_s, u"-muxers"_s}, cancel, ToolOutput::Standard));
    const auto missingMuxer = [&](const QString &name) {
        const QRegularExpression entry(u"^\\s*E\\s+%1(?:\\s|,)"_s.arg(name),
                                       QRegularExpression::MultilineOption);
        return entry.match(muxers).hasMatch() ? QString{} : u"The FFmpeg build does not provide the %1 muxer."_s.arg(name);
    };
    const auto mp4Reason = media.audioCodec == u"pcm_s24le"_s
        ? u"24-bit PCM is supported in Matroska and QuickTime. Select MKV or MOV."_s : missingMuxer(u"mp4"_s);
    return {{u"mkv"_s, u"Matroska"_s, missingMuxer(u"matroska"_s)},
            {u"mp4"_s, u"MPEG-4"_s, mp4Reason},
            {u"mov"_s, u"QuickTime"_s, missingMuxer(u"mov"_s)}};
}

std::optional<CodecPromotion> exportProject(const Project &project, const QString &root, const QString &output,
                   const Cancel &cancel, const std::function<void(ExportProgress)> &progress)
{
    const auto notify = [&](ExportProgress update) {
        if (progress)
            progress(update);
    };
    const QFileInfo outputInfo(output);
    const auto extension = outputInfo.suffix().toLower();
    require(!output.contains(QChar::Null) &&
                (extension == u"mkv"_s || extension == u"mp4"_s || extension == u"mov"_s),
            u"output must have a .mkv, .mp4 or .mov extension"_s);
    const auto muxer = extension == u"mkv"_s ? u"matroska"_s : extension;
    require(!outputInfo.exists() && !outputInfo.isSymbolicLink(), u"output already exists: %1"_s.arg(output));
    notify({ExportStage::Planning});
    // Bound the difference of two independently rounded timestamps.
    // MOV uses the coarser of the two ISO export clocks.
    const auto prepared = prepare(project, root, cancel, true, extension == u"mkv"_s ? 1000 : 40);
    const auto &reference = prepared.sources.at(prepared.plan.clips.front().clip.source);
    for (const auto &format : exportFormats(reference.info(), cancel)) {
        if (format.extension == extension)
            require(format.unavailableReason.isEmpty(), format.unavailableReason);
    }
    bool settsPrescale = false;
    if (reference.pcmBlockSize == 0) {
        // Newer setts evaluates expressions in input ticks by default.
        // This expression uses sample ticks, which were the older default.
        const auto help = runTool(u"ffmpeg"_s, {u"-hide_banner"_s, u"-h"_s, u"bsf=setts"_s}, cancel, ToolOutput::Standard);
        settsPrescale = help.contains("-prescale ");
    }
    qint64 videoDelay = 0;
    if (!reference.audio) {
        // All clips share one decode lead. This keeps DTS monotonic when
        // adjoining GOPs have different speeds or reorder depths.
        for (const auto &clip : prepared.plan.clips) {
            const auto &source = prepared.sources.at(clip.clip.source);
            if (clip.gridRate) {
                const auto frames = *source.videoTiming->reorderFrames;
                if (frames > 0)
                    videoDelay = std::max(videoDelay, frameTime(*clip.gridRate, frames, 1'000'000) + 1);
                continue;
            }
            const auto count = clip.videoPackets.end - clip.videoPackets.start;
            for (qsizetype i = 0; i < count; ++i) {
                const auto &packet = source.videoPackets[static_cast<size_t>(i + clip.videoPackets.start)];
                const auto offset = Wide{decodeOffsetUs(source, clip, i)} - presentationOffsetUs(source, clip, *packet.pts);
                if (offset > 0)
                    videoDelay = std::max(videoDelay, checkedTicks(offset + 1, u"video decode lead overflows"_s));
            }
        }
    }
    const auto parent = canonicalPath(projectDirectory(output));
    const auto destination = QDir(parent).filePath(outputInfo.fileName());
    const QTemporaryDir workspace(QDir(parent).filePath(u".spoolcut-XXXXXX"_s));
    require(workspace.isValid(), u"creating temporary files in %1: %2"_s.arg(parent, workspace.errorString()));
    const auto directory = canonicalPath(workspace.path());

    const auto manifestName = u"timeline.ffconcat"_s;
    const auto manifestPath = QDir(directory).filePath(manifestName);
    QFile manifest(manifestPath);
    const bool opened = manifest.open(QIODevice::WriteOnly | QIODevice::NewOnly);
    require(opened, manifest.errorString());
    constexpr QByteArrayView header("ffconcat version 1.0\n");
    require(manifest.write(header.data(), header.size()) == header.size(), u"writing concat manifest"_s);
    QCryptographicHash pcmHash(QCryptographicHash::Sha256);
    for (size_t i = 0; i < prepared.plan.clips.size(); ++i) {
        notify({ExportStage::Copying, i, prepared.plan.clips.size()});
        checkCancelled(cancel);
        const auto &clip = prepared.plan.clips[i];
        const auto &source = prepared.sources.at(clip.clip.source);
        const auto name = u"%1.%2"_s.arg(i).arg(clip.pcm ? u"mov"_s : u"mp4"_s);
        const auto path = QDir(directory).filePath(name);
        source.checkSource();
        context(u"copying clip %1 (%2)"_s.arg(i + 1).arg(clip.clip.source), [&] {
            writeClip(source, clip, path, pcmHash, settsPrescale, videoDelay, cancel);
            if (prepared.videoLimits)
                patchStagedConfiguration(path, source, *prepared.videoLimits);
        });
        appendClip(manifest, name, path, clip.durationUs);
    }
    const bool flushed = manifest.flush();
    require(flushed, manifest.errorString());
    manifest.close();

    const auto staged = QDir(directory).filePath(u"output.%1"_s.arg(extension));
    auto args = ffmpegOptions;
    args << u"-protocol_whitelist"_s << u"file"_s << u"-f"_s << u"concat"_s << u"-safe"_s;
#ifdef Q_OS_WIN
    const QString workingDirectory;
    args << u"0"_s << u"-auto_convert"_s << u"0"_s << u"-i"_s << mediaPath(manifestPath);
#else
    const auto &workingDirectory = directory;
    args << u"1"_s << u"-auto_convert"_s << u"0"_s << u"-i"_s << manifestName;
#endif
    args << u"-map"_s << u"0:v:0"_s << u"-disposition:v:0"_s << u"default"_s;
    if (reference.audio)
        args << u"-map"_s << u"0:a:0"_s << u"-disposition:a:0"_s << u"default"_s;
    else
        args << u"-bsf:v"_s << finalVideoDuration(prepared);
    if (extension != u"mkv"_s) {
        args << u"-movie_timescale"_s << u"1000000"_s
             << u"-video_track_timescale"_s << QString::number(extension == u"mov"_s ? 60'000 : stagingVideoTimescale)
             << u"-use_editlist"_s << u"1"_s
             << u"-tag:v"_s << (reference.video.parameter(u"codec_name"_s) == u"h264"_s ? u"avc1"_s : u"hvc1"_s);
        if (reference.audio && reference.pcmBlockSize == 0) {
            // A flat ISO edit list can trim the last AAC packet after a
            // leading offset. Fragments preserve the offset and packet.
            const auto &first = prepared.plan.clips.front();
            const auto ordinal = static_cast<size_t>(first.audioPackets.start);
            if (compare({1, reference.audioRate}, reference.audioSamplePts[ordinal],
                        reference.videoBase, first.clip.inPts) > 0) {
                // Some FFmpeg builds cannot infer AAC frame size from the
                // staging header. Supply packet durations explicitly and
                // let full packet and timing verification gate publication.
                args << u"-loglevel"_s << u"error"_s << u"-bsf:a"_s << u"setts=duration=1024"_s
                     << u"-movflags"_s << u"+frag_keyframe+delay_moov+default_base_moof"_s;
            }
        }
    }
    const auto joinAndVerify = [&](QStringList options) {
        copyOutput(options, muxer, staged);
        notify({ExportStage::Joining});
        context(u"joining copied clips"_s, [&] { runTool(u"ffmpeg"_s, options, cancel, ToolOutput::None, workingDirectory); });
        notify({ExportStage::Verifying});
        return context(u"verifying joined output"_s, [&] { return verify(staged, prepared, muxer, pcmHash.resultView(), videoDelay, cancel); });
    };

    if (const auto durationError = joinAndVerify(args); !durationError.isEmpty()) {
        require(reference.audio.has_value(), durationError);
        checkCancelled(cancel);
        QFile previous(staged);
        require(previous.remove(), u"replacing the staged output: %1"_s.arg(previous.errorString()));
        // Packet and stream verification succeeded. Reuse the copied clips
        // and correct the duration at muxing, then verify the new file in full.
        args << u"-bsf:v"_s << finalVideoDuration(prepared);
        const auto correctedDurationError = joinAndVerify(std::move(args));
        context(u"verifying joined output"_s, [&] {
            require(correctedDurationError.isEmpty(), correctedDurationError);
        });
    }
    for (const auto &[id, source] : prepared.sources)
        source.checkSource();
    checkCancelled(cancel);
    context(u"publishing %1"_s.arg(output), [&] { publish(staged, destination); });
    return prepared.plan.videoPromotion;
}

} // namespace spoolcut
