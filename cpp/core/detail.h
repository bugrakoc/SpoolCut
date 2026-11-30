// SPDX-License-Identifier: GPL-3.0-only
#pragma once

#include "spoolcut.h"

#include <QByteArray>
#include <QFile>
#include <QStringList>

#include <array>
#include <compare>
#include <limits>

namespace spoolcut::detail {

inline void require(bool condition, const QString &message)
{
    if (!condition)
        throw Error(message);
}

template<class Function>
decltype(auto) context(const QString &message, Function &&function)
{
    try {
        return std::forward<Function>(function)();
    } catch (const Error &error) {
        throw Error(message + QStringLiteral(": ") + QString::fromUtf8(error.what()));
    }
}

// The supported GCC/Clang toolchains provide signed 128-bit integers. Products of a
// difference of two i64 ticks and two positive i32 time-base terms fit in this type.
__extension__ using Wide = __int128;

TimeBase parseTimeBase(const QString &text);
std::strong_ordering compare(TimeBase base, Wide ticks, TimeBase other, Wide otherTicks);
qint64 checkedTicks(Wide value, const QString &message);
qint64 micros(TimeBase base, Wide ticks);
qint64 nearestSample(TimeBase base, Wide ticks, int rate);
QString ffmpegTime(qint64 value);
void checkCancelled(const Cancel &cancel);

QString absolutePath(const QString &path);
QString rootedPath(const QString &root, const QString &path);
QString canonicalPath(const QString &path);
QString mediaPath(const QString &path);
void publish(const QString &staged, const QString &destination);
void replaceProject(const QString &staged, const QString &destination);

struct SourceIdentity {
    quint64 volume;
    std::array<unsigned char, 16> id;
    quint64 size;
    qint64 modified;
    qint64 modifiedFraction;
    bool extended = false;
    static SourceIdentity read(QFile &file);
    bool operator==(const SourceIdentity &) const = default;
};

QString findTool(const QString &name, const QString &appDirectory);
enum class ToolOutput { None, Standard, Diagnostics };
QByteArray runTool(const QString &name, const QStringList &arguments, const Cancel &cancel,
                   ToolOutput output = ToolOutput::None, const QString &directory = {});

struct Stream {
    qint64 index;
    QString type;
    QString timeBase;
    QString averageFrameRate;
    QString reportedFrameRate;
    std::optional<qint64> startPts;
    std::optional<qint64> durationTicks;
    QJsonObject parameters;
    [[nodiscard]] QString parameter(const QString &name) const;
};

struct Packet {
    qint64 streamIndex;
    std::optional<qint64> pts;
    std::optional<qint64> dts;
    std::optional<qint64> duration;
    QString position;
    QString size;
    QString dataHash;
    bool key;
    bool usable;
};

std::vector<qint64> sampleClock(const std::vector<Packet> &packets, TimeBase base,
                                int rate, int blockSize, bool matroska, TimeBase videoBase = {1, 1},
                                const std::map<qint64, qsizetype> &aacCuts = {});

struct CodecLimits {
    int level;
    bool highTier;
    bool operator==(const CodecLimits &) const = default;
};

struct VideoHeaders {
    bool avc;
    int profile;
    CodecLimits declared;
    int width;
    int height;
    int displayWidth;
    int displayHeight;
    int bufferPictures;
    int reorderPictures;
    int pictureParameterSet;
    int bitDepthMinus8;
    bool baseProfileCompatible;
    int ctbLog2 = 0;
    int tileRows = 1;
    int tileColumns = 1;
};

struct VideoTiming {
    std::optional<qint64> reorderFrames;
    std::optional<VideoHeaders> headers;
    std::vector<int> slices;
    QString retimeUnavailable;
};

struct Media {
    QString path;
    QString sourcePath;
    QString demuxer;
    SourceIdentity identity;
    Stream video;
    std::optional<Stream> audio;
    TimeBase videoBase;
    TimeBase audioBase;
    qint64 audioFrameTicks;
    int audioRate;
    int pcmBlockSize;
    std::vector<qint64> audioSamplePts;
    std::vector<Packet> videoPackets;
    std::vector<Packet> audioPackets;
    std::map<qint64, qsizetype> cuts;
    qint64 videoEndPts;
    std::optional<TimeBase> nominalRate;
    FrameTiming timing;
    std::optional<VideoTiming> videoTiming;

    static Media open(const QString &path, const Cancel &cancel, bool hashPackets = false);
    [[nodiscard]] MediaInfo info() const;
    void checkSource() const;
};

void classifyTiming(Media &media, const Cancel &cancel);
PlaybackRatio playbackRatio(const Media &media, TimeBase timelineFps);
qint64 frameTime(TimeBase rate, Wide frames, qint64 ticksPerSecond);
qint64 frameNumber(TimeBase rate, TimeBase source, Wide ticks);
qint64 videoTimeNs(TimeBase base, Wide ticks, PlaybackRatio speed = {});
void inspectVideoHeaders(Media &media, VideoTiming &timing, const Cancel &cancel);
struct Prepared;
struct VideoSelection {
    const Media *media;
    const PlannedClip *clip;
};
std::optional<CodecLimits> verifyRetimeLoad(const std::vector<VideoSelection> &clips,
                                           const Cancel &cancel, qint64 muxClockUs = 0);
void verifyExportVideoLoad(const Prepared &prepared, const std::vector<const Packet *> &packets,
                           TimeBase base, bool matroska, qint64 durationUs, const Cancel &cancel);
QByteArray videoConfiguration(const Media &media, CodecLimits target);
void patchStagedConfiguration(const QString &file, const Media &media, CodecLimits target);
void verifyMovCoverArtClocks(const QString &path);
std::vector<quint32> aacFragmentDurations(const QString &path, int rate, size_t packetCount, const Cancel &cancel);
QString codecDeclaration(bool avc, CodecLimits limits);
qint64 presentationOffsetUs(const Media &media, const PlannedClip &clip, qint64 pts);
qint64 decodeOffsetUs(const Media &media, const PlannedClip &clip, qsizetype ordinal);
qint64 videoClockUs(Wide nanoseconds);

bool sameConfiguration(const QString &codec, const QString &left, const QString &right);
bool sameConfiguration(const QString &codec, const QByteArray &left, const QByteArray &right);
void verifyIsoVideoTag(const QString &codec, const QString &tag, const QString &extradata);
QString audioCodecLabel(const QString &codec);
void checkCompatibility(const Media &reference, const Media &other);

QByteArray decodeExtradata(const QString &dump);
QJsonObject probe(const QString &path, const QString &format, const QStringList &options,
                  const QString &fields, const Cancel &cancel);
std::vector<Packet> readPackets(const QString &path, const QString &format, const Cancel &cancel,
                                bool hashPackets = false);

struct Prepared {
    ExportPlan plan;
    std::map<QString, Media> sources;
    std::optional<CodecLimits> videoLimits;
};

PlannedClip planClip(const Media &media, const Clip &clip, TimeBase timelineFps,
                     qint64 timelineStart, qint64 videoClockNs = 0, qint64 gridFrames = 0);
ExportPlan planTimeline(const Project &project, const std::function<const Media &(const QString &)> &sourceFor,
                        const Cancel &cancel, std::optional<CodecLimits> *videoLimits = nullptr,
                        qint64 muxClockUs = 40);
Prepared prepare(const Project &project, const QString &root, const Cancel &cancel, bool hashPackets = false,
                 qint64 muxClockUs = 40);

} // namespace spoolcut::detail
