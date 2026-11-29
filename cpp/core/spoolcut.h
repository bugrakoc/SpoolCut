// SPDX-License-Identifier: GPL-3.0-only
#pragma once

#include <QJsonObject>
#include <QSize>
#include <QString>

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
};

enum class PlaybackSpeed { Half = 50, Normal = 100, Double = 200 };
double multiplier(PlaybackSpeed speed);

struct Clip {
    QString source;
    qint64 inPts;
    qint64 outPts;
    PlaybackSpeed speed = PlaybackSpeed::Normal;
    bool operator==(const Clip &) const = default;
};

struct Project {
    std::map<QString, QString> sources;
    std::vector<Clip> clips;
    static Project load(const QString &path);
    void save(const QString &path) const;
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
    [[nodiscard]] QJsonObject json() const;
    [[nodiscard]] QString audioLabel() const;
};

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
    [[nodiscard]] QJsonObject json() const;
};

struct ExportPlan {
    std::vector<PlannedClip> clips;
    qint64 durationUs;
    [[nodiscard]] QJsonObject json() const;
};

class IndexedSource {
public:
    static IndexedSource open(const QString &path, const Cancel &cancel);
    [[nodiscard]] const MediaInfo &info() const;
    [[nodiscard]] PlannedClip planClip(const Clip &clip, qint64 videoClockNs = 0) const;
    [[nodiscard]] qint64 timelineOffsetUs(const Clip &clip, qint64 point, qint64 clockNs) const;
    [[nodiscard]] double frameAt(const Clip &clip, double sourceSeconds) const;
    void checkSource() const;
    void checkCompatibility(const IndexedSource &other) const;

private:
    struct Data;
    explicit IndexedSource(std::shared_ptr<const Data> data) : data_(std::move(data)) {}
    std::shared_ptr<const Data> data_;
};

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
void exportProject(const Project &project, const QString &root, const QString &output,
                   const Cancel &cancel, const std::function<void(ExportProgress)> &progress = {});

// Retain parent components that can resolve through a symbolic link.
QString projectDirectory(const QString &projectFile);

// Resolve paths without folding symlink-sensitive parent components on Linux.
QString resolveProjectSource(const QString &root, const QString &path);

// Store sources inside the project directory as relative paths.
QString projectSourcePath(const QString &root, const QString &path);

} // namespace spoolcut
