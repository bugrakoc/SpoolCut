// SPDX-License-Identifier: GPL-3.0-only
#include "detail.h"

#include <QFileInfo>
#include <QJsonArray>
#include <QJsonDocument>
#include <QTemporaryDir>

#include <algorithm>
#include <set>

using namespace Qt::StringLiterals;

namespace spoolcut::detail {
namespace {

const auto streamFields = u"stream=index,codec_type,codec_name,codec_tag_string,profile,level,width,height,coded_width,coded_height,pix_fmt,field_order,color_space,color_range,color_transfer,color_primaries,chroma_location,sample_aspect_ratio,sample_fmt,sample_rate,channels,channel_layout,extradata,time_base,avg_frame_rate,r_frame_rate,start_pts,duration_ts:stream_disposition=attached_pic:stream_side_data=side_data_type"_s;
const auto packetFields = u"packet=stream_index,pts,dts,duration,pos,size,data_hash,flags:packet_side_data=side_data_type"_s;

enum class VideoCodec { H264, Hevc };

std::optional<qint64> integer(const QJsonValue &value)
{
    if (value.isUndefined() || value.isNull())
        return {};
    const auto number = value.toInteger(0);
    require(number == value.toInteger(1), u"invalid ffprobe integer"_s);
    return number;
}

QJsonArray array(const QJsonObject &object, const QString &key, bool optional = false)
{
    const auto value = object.value(key);
    require(value.isArray() || (optional && value.isUndefined()), u"invalid ffprobe %1"_s.arg(key));
    return value.toArray();
}

Stream parseStream(QJsonObject stream)
{
    const auto index = integer(stream.take(u"index"_s));
    const auto type = stream.take(u"codec_type"_s);
    const auto timeBase = stream.take(u"time_base"_s);
    const auto frameRate = stream.take(u"avg_frame_rate"_s);
    const auto reportedFrameRate = stream.take(u"r_frame_rate"_s);
    const auto start = integer(stream.take(u"start_pts"_s));
    const auto duration = integer(stream.take(u"duration_ts"_s));
    stream.remove(u"disposition"_s);
    stream.remove(u"tags"_s);
    stream.remove(u"side_data_list"_s);
    require(index && *index >= 0 && type.isString() && timeBase.isString(), u"invalid ffprobe stream"_s);
    return {*index, type.toString(), timeBase.toString(), frameRate.toString(), reportedFrameRate.toString(), start, duration, std::move(stream)};
}

void validateTimestamps(const std::vector<Packet> &packets, bool audio, bool allowMissingInitialDts = false)
{
    require(!packets.empty(), u"stream has no packets"_s);
    std::optional<qint64> previousDts;
    std::set<qint64> presentationTimes;
    for (const auto &packet : packets) {
        require(packet.pts.has_value(), u"source packet has no PTS"_s);
        if (packet.dts) {
            require(!previousDts || *packet.dts > *previousDts, u"source DTS is not strictly increasing"_s);
            require(*packet.dts <= *packet.pts, u"source DTS is later than PTS"_s);
            previousDts = packet.dts;
        } else {
            require(allowMissingInitialDts && !previousDts, u"source packet has no DTS"_s);
        }
        if (audio)
            require(packet.pts == packet.dts, u"audio PTS differs from DTS"_s);
        else
            require(presentationTimes.insert(*packet.pts).second, u"video packets share a PTS"_s);
    }
}

bool isIdr(QFile &file, qint64 position, qint64 remaining, VideoCodec codec, int lengthBytes)
{
    const auto header = codec == VideoCodec::H264 ? 1 : 2;
    while (remaining > 0) {
        require(remaining >= lengthBytes + header, u"truncated video NAL header"_s);
        require(file.seek(position), u"seeking to video NAL: %1"_s.arg(file.errorString()));
        const auto prefix = file.read(lengthBytes + 1);
        require(prefix.size() == lengthBytes + 1, u"truncated video NAL header"_s);
        qint64 length = 0;
        for (int i = 0; i < lengthBytes; ++i)
            length = (length << 8) | static_cast<unsigned char>(prefix[i]);
        require(length >= header && length <= remaining - lengthBytes, u"invalid video NAL length"_s);
        const auto byte = static_cast<unsigned char>(prefix[lengthBytes]);
        if (codec == VideoCodec::H264) {
            const auto type = byte & 0x1f;
            if (type == 5)
                return true;
            if ((type >= 1 && type <= 4) || (type >= 19 && type <= 21))
                return false;
        } else {
            const auto type = (byte >> 1) & 0x3f;
            if (type <= 31)
                return type == 19 || type == 20;
        }
        const auto consumed = lengthBytes + length;
        remaining -= consumed;
        position = checkedTicks(Wide{position} + consumed, u"video NAL position overflows"_s);
    }
    return false;
}

std::pair<std::map<qint64, qsizetype>, qint64> indexCuts(
    const std::vector<Packet> &packets, QFile &file, VideoCodec codec, int lengthBytes,
    bool demuxedKeys, const Cancel &cancel)
{
    std::vector<qint64> suffixMin(packets.size() + 1, std::numeric_limits<qint64>::max());
    for (auto index = packets.size(); index > 0; --index)
        suffixMin[index - 1] = std::min(suffixMin[index], *packets[index - 1].pts);

    std::map<qint64, qsizetype> cuts;
    const Packet *lastFrame = &packets.front();
    std::optional<qint64> prefixMax;
    qint64 keyOffset = 0;
    for (size_t index = 0; index < packets.size(); ++index) {
        const auto &packet = packets[index];
        const auto pts = *packet.pts;
        // A closed IDR must partition both decode and presentation order.
        if (packet.key) {
            checkCancelled(cancel);
            bool validSize = false;
            const auto size = packet.size.toLongLong(&validSize);
            require(validSize && size > 0, u"key packet has no valid size"_s);
            bool validPosition = false;
            const auto position = demuxedKeys ? keyOffset : packet.position.toLongLong(&validPosition);
            require((demuxedKeys || validPosition) && position >= 0 && size <= file.size() - position,
                    u"key packet has no valid payload position"_s);
            if (packet.usable && (!prefixMax || *prefixMax < pts) && suffixMin[index] == pts &&
                isIdr(file, position, size, codec, lengthBytes))
                cuts.emplace(pts, static_cast<qsizetype>(index));
            if (demuxedKeys)
                keyOffset += size;
        }
        if (!prefixMax || pts > *prefixMax) {
            prefixMax = pts;
            lastFrame = &packet;
        }
    }
    require(!demuxedKeys || keyOffset == file.size(), u"demuxed key packet sizes do not match"_s);
    require(!cuts.empty(), u"source has no closed IDR cut points"_s);
    require(lastFrame->duration && *lastFrame->duration > 0, u"final video frame has no duration"_s);
    const auto end = checkedTicks(Wide{*lastFrame->pts} + *lastFrame->duration, u"video end overflows"_s);
    return {std::move(cuts), end};
}

struct HevcConfiguration {
    QByteArray header;
    std::vector<std::pair<int, QByteArray>> nals;
    unsigned completeParameterSets = 0;
};

HevcConfiguration hevcConfiguration(const QByteArray &data)
{
    require(data.size() >= 23, u"incomplete HEVC header"_s);
    require(data[0] == 1, u"invalid HEVC configuration version"_s);
    const auto byte = [&](qsizetype pos) { return static_cast<unsigned char>(data[pos]); };
    const auto word = [&](qsizetype pos) { return (byte(pos) << 8) | byte(pos + 1); };
    HevcConfiguration result{data.first(22), {}};
    qsizetype pos = 23;
    for (int array = 0; array < byte(22); ++array) {
        require(data.size() - pos >= 3, u"incomplete HEVC array"_s);
        const int type = byte(pos) & 0x3f;
        const int count = word(pos + 1);
        if (type >= 32 && type <= 34 && count > 0 && (byte(pos) & 0x80) != 0)
            result.completeParameterSets |= 1U << (type - 32);
        pos += 3;
        for (int nal = 0; nal < count; ++nal) {
            require(data.size() - pos >= 2, u"missing HEVC NAL length"_s);
            const auto length = word(pos);
            pos += 2;
            require(length >= 2 && data.size() - pos >= length, u"incomplete HEVC NAL"_s);
            require(((byte(pos) >> 1) & 0x3f) == type, u"HEVC array has the wrong NAL type"_s);
            result.nals.emplace_back(type, data.mid(pos, length));
            pos += length;
        }
    }
    require(pos == data.size(), u"unexpected data after HEVC arrays"_s);
    // A muxer can rewrite reserved bits, clear advisory cadence fields,
    // and clear the parallelism hint when spatial segmentation is unspecified.
    result.header[13] = static_cast<char>(byte(13) & 0x0f);
    result.header[15] = static_cast<char>(byte(15) & 0x03);
    result.header[16] = static_cast<char>(byte(16) & 0x03);
    result.header[17] = static_cast<char>(byte(17) & 0x07);
    result.header[18] = static_cast<char>(byte(18) & 0x07);
    if (result.header[13] == 0 && byte(14) == 0)
        result.header[15] = 0;
    result.header[19] = 0;
    result.header[20] = 0;
    result.header[21] = static_cast<char>(byte(21) & 0x3f);
    // Matroska can reorder hvcC arrays or normalize their completeness flags.
    std::sort(result.nals.begin(), result.nals.end());
    return result;
}

void checkAvcConfiguration(const QByteArray &data)
{
    require(data.size() >= 7 && data[0] == 1, u"incomplete AVC configuration"_s);
    qsizetype pos = 6;
    const auto byte = [&](qsizetype offset) { return static_cast<unsigned char>(data[offset]); };
    const auto sets = [&](int count, int type) {
        require(count > 0, u"AVC decoder configuration is missing parameter sets"_s);
        for (int i = 0; i < count; ++i) {
            require(data.size() - pos >= 2, u"missing AVC NAL length"_s);
            const auto size = (byte(pos) << 8) | byte(pos + 1);
            pos += 2;
            require(size > 0 && data.size() - pos >= size && (byte(pos) & 31) == type,
                    u"invalid parameter set in AVC configuration"_s);
            pos += size;
        }
    };
    sets(byte(5) & 31, 7);
    require(pos < data.size(), u"missing AVC picture parameter sets"_s);
    sets(byte(pos++), 8);
}

bool hasLcAudioConfig(const Stream &audio)
{
    // Some fragmented ISO files leave FFprobe's decoded profile unset.
    // Recognize the compact MPEG-4 LC configuration and the common sync
    // extension that explicitly disables SBR.
    const auto config = decodeExtradata(audio.parameters.value(u"extradata"_s).toString());
    if (config.size() != 2 && config.size() != 5)
        return false;
    const auto byte = [&](qsizetype i) { return static_cast<unsigned char>(config[i]); };
    constexpr std::array rates{96000, 88200, 64000, 48000, 44100, 32000, 24000,
                               22050, 16000, 12000, 11025, 8000, 7350};
    const auto frequency = static_cast<size_t>(((byte(0) & 7) << 1) | (byte(1) >> 7));
    const int channelConfig = (byte(1) >> 3) & 15;
    return (byte(0) >> 3) == 2 && frequency < rates.size() &&
           audio.parameters.value(u"sample_rate"_s).toString().toInt() == rates[frequency] &&
           channelConfig > 0 && channelConfig <= 7 &&
           audio.parameters.value(u"channels"_s).toInt() == (channelConfig == 7 ? 8 : channelConfig) &&
           (byte(1) & 7) == 0 &&
           (config.size() == 2 || config.sliced(2) == QByteArray::fromHex("56e500"));
}

int hexDigit(char c)
{
    if (c >= '0' && c <= '9')
        return c - '0';
    if (c >= 'a' && c <= 'f')
        return c - 'a' + 10;
    if (c >= 'A' && c <= 'F')
        return c - 'A' + 10;
    return -1;
}

} // namespace

// Matroska timestamps may round an entire continuous sample clock to milliseconds.
std::vector<qint64> sampleClock(const std::vector<Packet> &packets, TimeBase base,
                                int rate, int blockSize, bool matroska,
                                TimeBase videoBase, const std::map<qint64, qsizetype> &aacCuts)
{
    const Wide denominator = base.denominator;
    const Wide step = Wide{base.numerator} * rate;
    const Wide error = matroska ? step / 2 : 0;
    const Wide videoPrecision = Wide{2} * videoBase.denominator;
    const auto videoRounding = matroska
        ? (Wide{videoBase.numerator} * rate + videoPrecision - 1) / videoPrecision
        : Wide{0};
    const auto floor = [](Wide value, Wide divisor) {
        const auto quotient = value / divisor;
        return value % divisor < 0 ? quotient - 1 : quotient;
    };
    Wide first = Wide{*packets.front().pts} * step;
    Wide lower = -floor(error - first, denominator);
    Wide upper = floor(first + error, denominator);
    Wide count = 0;
    Wide blockObserved = first;
    Wide blockSamples = 0;
    QString blockPosition;
    std::vector<qint64> result;
    result.reserve(packets.size() + 1);
    size_t runStart = 0;
    auto cut = aacCuts.begin();
    const auto finishRun = [&] {
        const auto origin = std::clamp(floor(first + denominator / 2, denominator), lower, upper);
        for (auto i = runStart; i < result.size(); ++i)
            result[i] = checkedTicks(origin + result[i], u"audio sample timestamp overflows"_s);
    };
    for (const auto &packet : packets) {
        const auto observed = Wide{*packet.pts} * step;
        if (matroska && !packet.position.isEmpty() && packet.position == blockPosition) {
            // FFmpeg derives the timestamps inside a lace from rounded block
            // duration. Check those inferred values against their own anchor.
            const auto delta = observed - blockObserved - (count - blockSamples) * denominator;
            require(delta >= -2 * step && delta <= 2 * step, u"Matroska lace duration does not match its audio samples"_s);
        } else {
            const auto packetLower = -floor(error - observed, denominator);
            const auto packetUpper = floor(observed + error, denominator);
            if (packetLower - count > upper && blockSize == 0 && !aacCuts.empty()) {
                // A cut can leave less than one AAC frame on each side with
                // no packet. Match the gap to a safe video boundary, using
                // only the quantization error of the Matroska video clock.
                const auto earliest = std::max(lower + count, packetLower - 1024) - videoRounding;
                const auto latest = std::min(packetUpper, upper + count + 1024) + videoRounding;
                while (cut != aacCuts.end() && nearestSample(videoBase, cut->first, rate) < earliest)
                    ++cut;
                if (cut != aacCuts.end() && nearestSample(videoBase, cut->first, rate) <= latest) {
                    finishRun();
                    runStart = result.size();
                    first = observed;
                    lower = packetLower;
                    upper = packetUpper;
                    count = 0;
                }
            }
            lower = std::max(lower, packetLower - count);
            upper = std::min(upper, packetUpper - count);
            require(lower <= upper, u"audio timestamps do not match a continuous sample clock or a safe AAC join"_s);
            blockObserved = observed;
            blockSamples = count;
            blockPosition = packet.position;
        }
        qint64 samples = 1024;
        if (blockSize != 0) {
            bool validSize = false;
            const auto size = packet.size.toLongLong(&validSize);
            require(validSize && size > 0 && size % blockSize == 0, u"PCM packet contains an incomplete sample"_s);
            samples = size / blockSize;
            if (!matroska)
                require(packet.duration && Wide{*packet.duration} * step == Wide{samples} * denominator,
                        u"PCM packet duration differs from its sample count"_s);
        }
        result.push_back(checkedTicks(count, u"audio sample count overflows"_s));
        count += samples;
    }
    result.push_back(checkedTicks(count, u"audio sample count overflows"_s));
    finishRun();
    return result;
}

bool sameConfiguration(const QString &codec, const QString &left, const QString &right)
{
    return left == right || (codec == u"hevc"_s &&
                             sameConfiguration(codec, decodeExtradata(left), decodeExtradata(right)));
}

bool sameConfiguration(const QString &codec, const QByteArray &left, const QByteArray &right)
{
    if (left == right)
        return true;
    // Matroska can clear the hvcC array completeness flag and reorder arrays.
    if (codec != u"hevc"_s)
        return false;
    const auto a = hevcConfiguration(left);
    const auto b = hevcConfiguration(right);
    return a.header == b.header && a.nals == b.nals;
}

void verifyIsoVideoTag(const QString &codec, const QString &tag, const QString &extradata)
{
    if (codec == u"hevc"_s) {
        require(tag == u"hvc1"_s && hevcConfiguration(decodeExtradata(extradata)).completeParameterSets == 7,
                u"output hvc1 track does not mark VPS, SPS and PPS arrays complete"_s);
    } else {
        require(tag == u"avc1"_s, u"output AVC track does not use the verified avc1 representation"_s);
    }
}

QString audioCodecLabel(const QString &codec)
{
    if (codec.isEmpty())
        return u"Video only"_s;
    if (codec == u"aac"_s)
        return u"AAC-LC"_s;
    if (codec == u"pcm_s24le"_s)
        return u"PCM 24-bit"_s;
    return codec;
}

QString Stream::parameter(const QString &name) const
{
    const auto value = parameters.value(name);
    require(value.isString(), u"stream %1 has no %2"_s.arg(index).arg(name));
    return value.toString();
}

QJsonObject probe(const QString &path, const QString &format, const QStringList &options,
                  const QString &fields, const Cancel &cancel)
{
    QStringList args{u"-v"_s, u"error"_s, u"-protocol_whitelist"_s, u"file"_s};
    if (!format.isEmpty())
        args << u"-f"_s << format;
    args += options;
    args << u"-show_entries"_s << fields << u"-of"_s << u"json"_s << u"-i"_s << mediaPath(path);
    const auto bytes = runTool(u"ffprobe"_s, args, cancel, ToolOutput::Standard);
    QJsonParseError error{};
    const auto json = QJsonDocument::fromJson(bytes, &error);
    require(error.error == QJsonParseError::NoError && json.isObject(), u"reading ffprobe JSON: %1"_s.arg(error.errorString()));
    return json.object();
}

std::vector<Packet> readPackets(const QString &path, const QString &format, const Cancel &cancel, bool hashPackets)
{
    QStringList options{u"-show_packets"_s};
    if (hashPackets)
        options << u"-show_data_hash"_s << u"sha256"_s;
    const auto probed = array(probe(path, format, options, packetFields, cancel), u"packets"_s, true);
    std::vector<Packet> packets;
    packets.reserve(static_cast<size_t>(probed.size()));
    for (const auto &value : probed) {
        const auto packet = value.toObject();
        const auto index = integer(packet.value(u"stream_index"_s));
        const auto flags = packet.value(u"flags"_s);
        require(index && *index >= 0 && flags.isString(), u"invalid ffprobe packet"_s);
        const auto flagText = flags.toString();
        packets.push_back({*index,
                           integer(packet.value(u"pts"_s)), integer(packet.value(u"dts"_s)),
                           integer(packet.value(u"duration"_s)), packet.value(u"pos"_s).toString(),
                           packet.value(u"size"_s).toString(), packet.value(u"data_hash"_s).toString(), flagText.contains(QLatin1Char('K')),
                           !flagText.contains(QLatin1Char('C')) && !flagText.contains(QLatin1Char('D')) &&
                               array(packet, u"side_data_list"_s, true).isEmpty()});
    }
    return packets;
}

QByteArray decodeExtradata(const QString &dump)
{
    QByteArray data;
    for (const auto &line : dump.toLatin1().split('\n')) {
        if (line.isEmpty())
            continue;
        const auto start = line.indexOf(": ");
        require(start >= 0, u"invalid ffprobe hex dump"_s);
        const auto columns = line.indexOf("  ", start + 2);
        require(columns >= 0, u"invalid ffprobe hex columns"_s);
        for (const auto &group : line.mid(start + 2, columns - start - 2).split(' ')) {
            require(group.size() % 2 == 0, u"invalid hex byte"_s);
            for (qsizetype i = 0; i < group.size(); i += 2) {
                const auto high = hexDigit(group[i]);
                const auto low = hexDigit(group[i + 1]);
                require(high >= 0 && low >= 0, u"invalid hex byte"_s);
                data.append(static_cast<char>((high << 4) | low));
            }
        }
    }
    return data;
}

Media Media::open(const QString &input, const Cancel &cancel, bool hashPackets)
{
    checkCancelled(cancel);
    const auto path = canonicalPath(input);
    const auto sourcePath = absolutePath(input);
    require(QFileInfo(path).isFile(), u"source must be a regular file"_s);
    QFile file(path);
    const bool opened = file.open(QIODevice::ReadOnly);
    require(opened, file.errorString());
    const auto identity = SourceIdentity::read(file);

    const auto metadata = probe(path, {}, {u"-show_data"_s, u"-show_streams"_s, u"-show_format"_s},
                                streamFields + u":format=format_name"_s, cancel);
    const auto detected = metadata.value(u"format"_s).toObject().value(u"format_name"_s).toString();
    const bool matroska = detected == u"matroska,webm"_s;
    require(matroska || detected == u"mov,mp4,m4a,3gp,3g2,mj2"_s, u"expected an MKV, MP4 or MOV input"_s);
    const auto demuxer = matroska ? u"matroska"_s : u"mov"_s;
    const auto streams = array(metadata, u"streams"_s);
    std::optional<Stream> video;
    std::optional<Stream> audio;
    for (const auto &value : streams) {
        const auto stream = value.toObject();
        const auto type = stream.value(u"codec_type"_s).toString();
        const auto pic = stream.value(u"disposition"_s).toObject().value(u"attached_pic"_s).toInt();
        if (type != u"audio"_s && (type != u"video"_s || pic != 0))
            continue;
        auto &selected = type == u"audio"_s ? audio : video;
        require(!selected, u"source has multiple %1 streams"_s.arg(type));
        require(array(stream, u"side_data_list"_s, true).isEmpty(),
                u"stream side data such as a rotation matrix is not supported"_s);
        selected = parseStream(stream);
    }
    require(video.has_value(), u"missing video stream"_s);

    const auto videoCodec = video->parameter(u"codec_name"_s);
    const auto tag = video->parameter(u"codec_tag_string"_s);
    const bool isAvc = videoCodec == u"h264"_s;
    require((isAvc && (matroska || tag == u"avc1"_s || tag == u"avc3"_s)) ||
                (videoCodec == u"hevc"_s && (matroska || tag == u"hvc1"_s || tag == u"hev1"_s)),
            u"expected H.264 (avc1/avc3) or HEVC (hvc1/hev1) video"_s);
    const auto codec = isAvc ? VideoCodec::H264 : VideoCodec::Hevc;
    const auto audioCodec = audio ? audio->parameter(u"codec_name"_s) : QString{};
    const bool pcm = audioCodec == u"pcm_s24le"_s;
    if (audio && !pcm) {
        const auto profile = audio->parameters.value(u"profile"_s).toString();
        require(audioCodec == u"aac"_s &&
                    (profile == u"LC"_s || (profile.isEmpty() && hasLcAudioConfig(*audio))),
                u"expected AAC-LC audio or 24-bit little-endian PCM, found %1"_s.arg(audioCodec));
        audio->parameters.insert(u"profile"_s, u"LC"_s);
    }
    const auto channels = audio ? audio->parameters.value(u"channels"_s).toInt() : 0;
    if (pcm) {
        require(channels == 1 || channels == 2, u"24-bit PCM must be mono or stereo"_s);
        const auto layout = audio->parameters.value(u"channel_layout"_s).toString();
        const auto canonical = channels == 1 ? u"mono"_s : u"stereo"_s;
        require(layout.isEmpty() || layout == canonical, u"unsupported PCM channel layout"_s);
        audio->parameters.insert(u"channel_layout"_s, canonical);
    }
    const auto videoBase = parseTimeBase(video->timeBase);
    const auto audioBase = audio ? parseTimeBase(audio->timeBase) : TimeBase{1, 1};
    bool validRate = false;
    const auto rate = audio ? audio->parameter(u"sample_rate"_s).toInt(&validRate) : 0;
    const auto frameNumerator = qint64{1024} * audioBase.denominator;
    const auto frameDenominator = qint64{rate} * audioBase.numerator;
    require(!audio || (validRate && rate > 0), u"audio has an invalid sample rate"_s);
    require(!audio || pcm || matroska || frameNumerator % frameDenominator == 0,
            u"audio time base does not represent a whole AAC frame"_s);

    std::vector<Packet> videoPackets;
    std::vector<Packet> audioPackets;
    for (auto &packet : readPackets(path, demuxer, cancel, hashPackets)) {
        if (packet.streamIndex == video->index)
            videoPackets.push_back(std::move(packet));
        else if (audio && packet.streamIndex == audio->index)
            audioPackets.push_back(std::move(packet));
    }
    validateTimestamps(videoPackets, false, matroska);
    if (audio)
        validateTimestamps(audioPackets, true);
    if (audio && !pcm && !matroska && compare(audioBase, 1, {1, rate}, 1) == 0 &&
        std::any_of(audioPackets.begin(), audioPackets.end(), [](const Packet &packet) { return !packet.duration; })) {
        // Restore only durations supported by the actual sample table.
        // The planner still validates each selected duration and packet flags.
        const auto durations = aacFragmentDurations(path, rate, audioPackets.size(), cancel);
        for (size_t i = 0; i < durations.size(); ++i) {
            if (!audioPackets[i].duration)
                audioPackets[i].duration = durations[i];
        }
    }

    const auto config = decodeExtradata(video->parameter(u"extradata"_s));
    const auto lengthOffset = isAvc ? 4 : 21;
    require(!config.isEmpty() && config.front() == 1, u"invalid video decoder configuration"_s);
    require(config.size() > lengthOffset, u"missing NAL length size"_s);
    const auto lengthBytes = (config[lengthOffset] & 3) + 1;
    if (isAvc) {
        checkAvcConfiguration(config);
    } else {
        const auto hevc = hevcConfiguration(config);
        for (const int type : {32, 33, 34}) {
            require(std::any_of(hevc.nals.begin(), hevc.nals.end(),
                                [=](const auto &nal) { return nal.first == type; }),
                    u"HEVC decoder configuration is missing VPS, SPS or PPS"_s);
        }
    }
    std::optional<QTemporaryDir> keyDirectory;
    QFile demuxedKeys;
    // ISO staging uses avc1/hvc1. Verify every packet, including packets
    // that do not start a GOP, before declaring this representation safe.
    const auto types = isAvc ? u"7|8|13|15"_s : u"32-34"_s;
    const auto streamId = u"0:%1"_s.arg(video->index);
    const auto parameterSets = runTool(u"ffmpeg"_s,
            {u"-v"_s, u"error"_s, u"-nostdin"_s, u"-xerror"_s, u"-protocol_whitelist"_s, u"file"_s,
             u"-f"_s, demuxer, u"-i"_s, mediaPath(path), u"-map"_s, streamId, u"-c"_s, u"copy"_s,
             u"-bsf:v"_s, u"filter_units=pass_types=%1"_s.arg(types),
             u"-f"_s, u"hash"_s, u"-hash"_s, u"sha256"_s, u"-"_s}, cancel, ToolOutput::Standard);
    require(parameterSets.trimmed() == "SHA256=e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
            u"Video has in-band parameter sets. SpoolCut requires a complete out-of-band AVC/HEVC configuration."_s);

    if (matroska) {
        // Matroska positions point at block headers and may repeat for laced packets.
        keyDirectory.emplace();
        require(keyDirectory->isValid(), u"creating Matroska inspection directory"_s);
        const auto keyPath = keyDirectory->filePath(u"key-packets.bin"_s);
        runTool(u"ffmpeg"_s, {u"-v"_s, u"error"_s, u"-nostdin"_s, u"-xerror"_s, u"-n"_s,
                             u"-protocol_whitelist"_s, u"file"_s, u"-f"_s, demuxer, u"-i"_s,
                             mediaPath(path), u"-map"_s, streamId,
                             u"-c"_s, u"copy"_s, u"-bsf:v"_s, u"noise=drop=not(key)"_s,
                             u"-f"_s, u"data"_s, mediaPath(keyPath)}, cancel);
        demuxedKeys.setFileName(keyPath);
        const bool openedKeys = demuxedKeys.open(QIODevice::ReadOnly);
        require(openedKeys, demuxedKeys.errorString());
    }
    auto [cuts, end] = indexCuts(videoPackets, matroska ? demuxedKeys : file, codec, lengthBytes, matroska, cancel);
    // MOV and MP4 declare the video track duration explicitly. Demuxed
    // packet durations can still be inferred from the original codec clock
    // after a lossless remux. Validate the container end on the frame grid.
    if (!audio && !matroska && video->startPts && video->durationTicks && *video->durationTicks > 0)
        end = checkedTicks(Wide{*video->startPts} + *video->durationTicks, u"video track end overflows"_s);
    const int blockSize = pcm ? 3 * channels : 0;
    auto samplePts = audio ? sampleClock(audioPackets, audioBase, rate, blockSize, matroska, videoBase, cuts)
                           : std::vector<qint64>{};
    Media media{path, sourcePath, demuxer, identity, std::move(*video), std::move(audio), videoBase, audioBase,
                frameDenominator == 0 ? 0 : frameNumerator / frameDenominator, rate, blockSize, std::move(samplePts),
                std::move(videoPackets), std::move(audioPackets), std::move(cuts), end, {}, FrameTiming::Unknown, {}};
    classifyTiming(media, cancel);
    media.checkSource();
    return media;
}

void Media::checkSource() const
{
    context(u"checking source %1"_s.arg(sourcePath), [&] {
        require(QFileInfo(sourcePath).isFile(), u"source is no longer a regular file"_s);
        QFile file(sourcePath);
        const bool opened = file.open(QIODevice::ReadOnly);
        require(opened, file.errorString());
        require(SourceIdentity::read(file) == identity, u"source changed or was replaced during operation"_s);
    });
}

MediaInfo Media::info() const
{
    std::vector<qint64> safe;
    for (const auto &[pts, index] : cuts)
        safe.push_back(pts);
    std::vector<qint64> keyframes;
    for (const auto &packet : videoPackets) {
        if (packet.key && packet.usable)
            keyframes.push_back(*packet.pts);
    }
    std::sort(keyframes.begin(), keyframes.end());
    std::optional<TimeBase> rate;
    if (!video.averageFrameRate.isEmpty()) {
        try {
            rate = parseTimeBase(video.averageFrameRate);
        } catch (const Error &) {
            // Frame rate is informational and ffprobe can report 0/0.
        }
    }
    return {video.parameter(u"codec_name"_s), audio ? audio->parameter(u"codec_name"_s) : QString{}, videoBase,
            std::move(safe), videoEndPts,
            {video.parameters.value(u"width"_s).toInt(), video.parameters.value(u"height"_s).toInt()},
            rate, std::move(keyframes), nominalRate, timing};
}

} // namespace spoolcut::detail

namespace spoolcut {

MediaInfo inspect(const QString &path, const Cancel &cancel)
{
    return detail::context(u"inspecting %1"_s.arg(path), [&] { return detail::Media::open(path, cancel).info(); });
}

struct IndexedSource::Data {
    detail::Media media;
    MediaInfo info;
    std::vector<qint64> framePts;
};

IndexedSource IndexedSource::open(const QString &path, const Cancel &cancel)
{
    auto media = detail::context(u"inspecting %1"_s.arg(path), [&] { return detail::Media::open(path, cancel); });
    std::vector<qint64> points;
    points.reserve(media.videoPackets.size());
    for (const auto &packet : media.videoPackets)
        points.push_back(*packet.pts);
    std::sort(points.begin(), points.end());
    auto info = media.info();
    return IndexedSource(std::make_shared<Data>(Data{std::move(media), std::move(info), std::move(points)}));
}

ExportPlan planIndexedProject(const Project &project,
                 const std::function<const IndexedSource &(const QString &)> &lookup)
{
    const Cancel cancel{false};
    return detail::planTimeline(project, [&](const QString &id) -> const detail::Media & {
        return lookup(id).data_->media;
    }, cancel);
}

const MediaInfo &IndexedSource::info() const { return data_->info; }
PlannedClip IndexedSource::planClip(const Clip &clip, TimeBase timelineFps, qint64 videoClockNs) const
{
    auto result = detail::planClip(data_->media, clip, timelineFps, detail::videoClockUs(videoClockNs), videoClockNs);
    (void)detail::verifyRetimeLoad({{&data_->media, &result}}, Cancel{false});
    return result;
}
PlaybackRatio IndexedSource::playbackRatio(TimeBase timelineFps) const
{
    return detail::playbackRatio(data_->media, timelineFps);
}
void IndexedSource::checkSource() const { data_->media.checkSource(); }
void IndexedSource::checkCompatibility(const IndexedSource &other) const
{
    detail::checkCompatibility(data_->media, other.data_->media);
}

QString MediaInfo::audioLabel() const { return detail::audioCodecLabel(audioCodec); }

qint64 IndexedSource::timelineOffsetUs(const PlannedClip &clip, qint64 point, qint64 clockNs) const
{
    const auto &media = data_->media;
    const auto ticks = detail::Wide{point} - clip.clip.inPts;
    if (media.audio)
        return detail::micros(media.videoBase, ticks);
    const auto offsetNs = clip.gridRate
        ? detail::frameTime(*clip.gridRate, detail::frameNumber(*media.nominalRate, media.videoBase, ticks), 1'000'000'000)
        : detail::videoTimeNs(media.videoBase, ticks, clip.speed);
    return detail::videoClockUs(detail::Wide{clockNs} + offsetNs) - detail::videoClockUs(clockNs);
}

double IndexedSource::frameAt(const Clip &clip, double sourceSeconds) const
{
    const auto base = data_->media.videoBase;
    const auto first = data_->framePts.begin();
    const auto index = std::partition_point(first, data_->framePts.end(), [&](qint64 pts) {
        return pts < clip.outPts && base.seconds(pts) <= sourceSeconds;
    });
    const auto pts = index == first ? clip.inPts : std::max(clip.inPts, *std::prev(index));
    return base.seconds(pts);
}

} // namespace spoolcut
