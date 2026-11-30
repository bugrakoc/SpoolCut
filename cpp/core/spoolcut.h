// SPDX-License-Identifier: GPL-3.0-only
#pragma once

#include <QJsonObject>
#include <QSize>
#include <QString>
#include <QStringList>

#include <atomic>
#include <functional>
#include <map>
#include <memory>
#include <optional>
#include <stdexcept>
#include <utility>
#include <vector>

namespace spoolcut {

using Cancel = std::atomic_bool;

class Error : public std::runtime_error {
public:
    explicit Error(const QString &message) : std::runtime_error(message.toUtf8().constData()) {}
};

struct TimeBase {
    int numerator;
    int denominator;
    [[nodiscard]] double seconds(qint64 ticks) const;
    [[nodiscard]] QJsonObject json() const;
    [[nodiscard]] QString fraction() const;
    bool operator==(const TimeBase &) const = default;
};

struct PlaybackRatio {
    qint64 numerator = 1;
    qint64 denominator = 1;
    [[nodiscard]] double multiplier() const;
    [[nodiscard]] QString fraction() const;
    bool operator==(const PlaybackRatio &) const = default;
};

enum class FrameTiming { Unknown, Constant, Irregular, Variable };

struct Clip {
    QString source;
    qint64 inPts;
    qint64 outPts;
    bool operator==(const Clip &) const = default;
};

struct MediaInfo;

struct Project {
    std::map<QString, QString> sources;
    std::vector<Clip> clips;
    std::optional<TimeBase> timelineFps;
    bool manualFps = false;
    // Present only while reading projects written before timeline FPS existed.
    std::optional<std::vector<int>> legacySpeedPercent;
    static Project load(const QString &path);
    void save(const QString &path) const;
    void migrateTimeline(const std::function<const MediaInfo &(const QString &)> &lookup);
    bool operator==(const Project &) const = default;
};

struct MediaInfo {
    QString videoCodec;
    QString audioCodec;
    TimeBase videoBase;
    std::vector<qint64> safeInPts;
    qint64 videoEndPts;
    QSize resolution;
    std::optional<TimeBase> averageFrameRate;
    std::vector<qint64> keyframePts;
    std::optional<TimeBase> nominalFrameRate;
    FrameTiming timing;
    [[nodiscard]] QJsonObject json() const;
    [[nodiscard]] QString audioLabel() const;
};

const std::vector<TimeBase> &timelineFpsPresets();
TimeBase validatedTimelineFps(TimeBase rate);

struct PacketRange {
    qsizetype start;
    qsizetype end;
    [[nodiscard]] QJsonObject json() const;
};

struct PcmRange {
    qint64 firstSample;
    qint64 sampleCount;
    qint64 skipSamplesInFirstPacket;
};

struct PlannedClip {
    Clip clip;
    qint64 timelineStartUs;
    qint64 durationUs;
    PacketRange videoPackets;
    PacketRange audioPackets;
    std::optional<PcmRange> pcm;
    qint64 durationNs = 0;
    PlaybackRatio speed{};
    std::optional<TimeBase> gridRate{};
    QString originalVideoDeclaration{};
    [[nodiscard]] QJsonObject json() const;
};

struct CodecPromotion {
    QStringList originalDeclarations;
    QString outputDeclaration;
};

struct ExportPlan {
    std::vector<PlannedClip> clips;
    qint64 durationUs;
    std::optional<TimeBase> timelineFps{};
    std::optional<CodecPromotion> videoPromotion{};
    [[nodiscard]] QJsonObject json() const;
};

class IndexedSource {
public:
    static IndexedSource open(const QString &path, const Cancel &cancel);
    [[nodiscard]] const MediaInfo &info() const;
    [[nodiscard]] PlannedClip planClip(const Clip &clip, TimeBase timelineFps, qint64 videoClockNs = 0) const;
    [[nodiscard]] PlaybackRatio playbackRatio(TimeBase timelineFps) const;
    [[nodiscard]] qint64 timelineOffsetUs(const PlannedClip &clip, qint64 point, qint64 clockNs) const;
    [[nodiscard]] double frameAt(const Clip &clip, double sourceSeconds) const;
    void checkSource() const;
    void checkCompatibility(const IndexedSource &other) const;

private:
    friend ExportPlan planIndexedProject(const Project &project,
                 const std::function<const IndexedSource &(const QString &)> &lookup);
    struct Data;
    explicit IndexedSource(std::shared_ptr<const Data> data) : data_(std::move(data)) {}
    std::shared_ptr<const Data> data_;
};

ExportPlan planIndexedProject(const Project &project,
                 const std::function<const IndexedSource &(const QString &)> &lookup);

struct ExportFormat {
    QString extension;
    QString name;
    QString unavailableReason;
};

std::vector<ExportFormat> exportFormats(const MediaInfo &media, const Cancel &cancel);

enum class ExportStage { Planning, Copying, Joining, Verifying };
struct ExportProgress {
    ExportStage stage;
    size_t completed = 0;
    size_t total = 0;
};

MediaInfo inspect(const QString &path, const Cancel &cancel);
ExportPlan plan(const Project &project, const QString &root, const Cancel &cancel);
std::optional<CodecPromotion> exportProject(const Project &project, const QString &root, const QString &output,
                   const Cancel &cancel, const std::function<void(ExportProgress)> &progress = {});

// Retain parent components that can resolve through a symbolic link.
QString projectDirectory(const QString &projectFile);

// Resolve paths without folding symlink-sensitive parent components on Linux.
QString resolveProjectSource(const QString &root, const QString &path);

// Store sources inside the project directory as relative paths.
QString projectSourcePath(const QString &root, const QString &path);

} // namespace spoolcut
