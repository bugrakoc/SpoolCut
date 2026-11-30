// SPDX-License-Identifier: GPL-3.0-only
#include "editor.h"

#include <QFileInfo>

#include <algorithm>
#include <cmath>
#include <limits>

using namespace Qt::StringLiterals;

namespace spoolcut {
namespace {

QString sourceId(Project &project, const QString &path)
{
    for (const auto &[id, file] : project.sources) {
        if (file == path)
            return id;
    }
    size_t number = 1;
    auto id = u"source-1"_s;
    while (project.sources.contains(id))
        id = u"source-%1"_s.arg(++number);
    project.sources.emplace(id, path);
    return id;
}

bool validRange(const IndexedSource &source, const Clip &clip, TimeBase rate)
{
    try {
        (void)source.planClip(clip, rate);
        return true;
    } catch (const Error &) {
        return false;
    }
}

void sortByDistance(std::vector<qint64> &points, TimeBase base, double target)
{
    std::stable_sort(points.begin(), points.end(), [&](qint64 a, qint64 b) {
        return std::abs(base.seconds(a) - target) < std::abs(base.seconds(b) - target);
    });
}

} // namespace

double Segment::sourceAt(double timelineSeconds) const
{
    return sourceStart + (timelineSeconds - static_cast<double>(startUs) / 1e6) * speed.multiplier();
}

double Segment::timelineOffset(double sourceTime) const
{
    return (sourceTime - sourceStart) / speed.multiplier();
}

void Editor::open(const QString &path)
{
    auto project = Project::load(path);
    const auto root = projectDirectory(path);
    for (auto &[id, source] : project.sources)
        source = resolveProjectSource(root, source);
    *this = Editor{};
    project_ = std::move(project);
    saved_ = project_;
    path_ = path;
}

void Editor::save(const QString &path)
{
    auto portable = project_;
    const auto root = projectDirectory(path);
    for (auto &[id, source] : portable.sources)
        source = projectSourcePath(root, source);
    portable.save(path);
    saved_ = project_;
    path_ = path;
}

void Editor::setIndex(const QString &path, SourceResult result)
{
    media_.insert_or_assign(path, std::move(result));
}

const SourceResult *Editor::indexResult(const QString &path) const
{
    const auto item = media_.find(path);
    return item == media_.end() ? nullptr : &item->second;
}

const IndexedSource &Editor::index(const QString &id) const
{
    return index(project_, id);
}

const IndexedSource &Editor::index(const Project &project, const QString &id) const
{
    const auto path = project.sources.find(id);
    if (path == project.sources.end())
        throw Error(u"Unknown source %1"_s.arg(id));
    if (const auto *result = indexResult(path->second)) {
        if (const auto *source = std::get_if<IndexedSource>(result))
            return *source;
        throw Error(std::get<QString>(*result));
    }
    throw Error(u"%1 is being inspected"_s.arg(QFileInfo(path->second).fileName()));
}

ExportPlan Editor::plan(const Project &candidate) const
{
    return planIndexedProject(candidate, [&](const QString &id) -> const IndexedSource & {
        return index(candidate, id);
    });
}

void Editor::migrateLegacy()
{
    if (!project_.legacySpeedPercent)
        return;
    for (const auto &clip : project_.clips) {
        const auto item = project_.sources.find(clip.source);
        const auto *result = item == project_.sources.end() ? nullptr : indexResult(item->second);
        if (!result || !std::holds_alternative<IndexedSource>(*result))
            return;
    }
    auto next = project_;
    next.migrateTimeline([&](const QString &id) -> const MediaInfo & { return index(id).info(); });
    (void)plan(next);
    if (saved_ == project_)
        saved_ = next;
    project_ = std::move(next);
}

void Editor::apply(Project next)
{
    if (next == project_)
        return;
    undo_.push_back(std::move(project_));
    project_ = std::move(next);
    redo_.clear();
}

void Editor::import(const QStringList &paths)
{
    auto next = project_;
    for (const auto &path : paths)
        sourceId(next, path);
    apply(std::move(next));
}

void Editor::relink(const QString &id, const QString &path, IndexedSource source)
{
    auto next = project_;
    next.sources.at(id) = path;
    const auto *previous = indexResult(project_.sources.at(id));
    if (const auto *old = previous ? std::get_if<IndexedSource>(previous) : nullptr) {
        if (old->info().nominalFrameRate != source.info().nominalFrameRate ||
            old->info().videoBase != source.info().videoBase)
            throw Error(u"The replacement changes the original frame rate or source time base."_s);
    }
    const bool used = std::any_of(next.clips.begin(), next.clips.end(), [&](const Clip &clip) {
        return clip.source == id;
    });
    if (!used) {
        setIndex(path, std::move(source));
        apply(std::move(next));
        return;
    }
    bool complete = true;
    for (const auto &clip : next.clips) {
        if (clip.source == id) {
            const auto rate = next.timelineFps ? next.timelineFps : source.info().nominalFrameRate;
            if (!rate)
                throw Error(u"The replacement has no reliable nominal frame rate."_s);
            (void)source.planClip(clip, *rate);
        } else {
            const auto *other = indexResult(next.sources.at(clip.source));
            if (const auto *indexed = other ? std::get_if<IndexedSource>(other) : nullptr)
                indexed->checkCompatibility(source);
            else
                complete = false;
        }
    }
    if (complete) {
        const auto lookup = [&](const QString &sourceId) -> const IndexedSource & {
            return sourceId == id ? source : index(next, sourceId);
        };
        next.migrateTimeline([&](const QString &sourceId) -> const MediaInfo & {
            return lookup(sourceId).info();
        });
        (void)planIndexedProject(next, lookup);
    }
    setIndex(path, std::move(source));
    apply(std::move(next));
}

std::vector<Segment> Editor::segments() const
{
    const auto planned = plan(project_);
    std::vector<Segment> result;
    result.reserve(planned.clips.size());
    qint64 clockNs = 0;
    for (const auto &entry : planned.clips) {
        const auto &clip = entry.clip;
        const auto &source = index(clip.source);
        const auto &info = source.info();
        const auto base = info.videoBase;
        Segment segment{project_.sources.at(clip.source), entry.timelineStartUs,
                        entry.timelineStartUs + entry.durationUs,
                        base.seconds(clip.inPts), base.seconds(clip.outPts), {}, entry.speed, *planned.timelineFps};
        const auto first = std::lower_bound(info.safeInPts.begin(), info.safeInPts.end(), clip.inPts);
        const auto last = std::lower_bound(first, info.safeInPts.end(), clip.outPts);
        segment.safePoints.reserve(static_cast<size_t>(last - first));
        for (auto point = first; point != last; ++point) {
            const auto offset = source.timelineOffsetUs(entry, *point, clockNs);
            if (offset >= 0 && offset < entry.durationUs)
                segment.safePoints.push_back(entry.timelineStartUs + offset);
        }
        clockNs += entry.durationNs;
        result.push_back(std::move(segment));
    }
    return result;
}

Project Editor::prepareFps(std::optional<TimeBase> rate) const
{
    if (project_.legacySpeedPercent)
        throw Error(u"The older project must have a compatible timeline FPS before editing. Relink its sources or open it in the previous version."_s);
    auto next = project_;
    next.manualFps = rate.has_value();
    next.timelineFps = rate ? std::optional{validatedTimelineFps(*rate)} :
                             next.clips.empty() ? std::nullopt : project_.timelineFps;
    (void)plan(next);
    return next;
}

void Editor::insertClip(Project &next, const Clip &clip, size_t slot, std::optional<TimeBase> preferred) const
{
    if (next.legacySpeedPercent)
        throw Error(u"Resolve the older project's timeline FPS before adding clips."_s);
    if (preferred) {
        next.timelineFps = validatedTimelineFps(*preferred);
        next.manualFps = true;
    }
    if (!next.timelineFps) {
        next.timelineFps = index(next, clip.source).info().nominalFrameRate;
        if (!next.timelineFps)
            throw Error(u"The source nominal FPS is ambiguous from stream metadata and packet timing."_s);
    }
    slot = std::min(slot, next.clips.size());
    next.clips.insert(next.clips.begin() + static_cast<qsizetype>(slot), clip);
    (void)plan(next);
}

Project Editor::prepareInsert(const QString &id, size_t slot, std::optional<TimeBase> alternative) const
{
    const auto &source = index(id);
    const auto &info = source.info();
    if (info.safeInPts.empty())
        throw Error(u"No safe cut was found"_s);
    const auto rate = alternative ? alternative : project_.timelineFps ? project_.timelineFps : info.nominalFrameRate;
    if (!rate)
        throw Error(u"The source nominal FPS is ambiguous from stream metadata and packet timing."_s);
    (void)source.playbackRatio(*rate);
    if (info.audioCodec.isEmpty()) {
        auto next = project_;
        insertClip(next, {id, info.safeInPts.front(), info.videoEndPts}, slot, alternative);
        return next;
    }
    auto ends = info.safeInPts;
    ends.push_back(info.videoEndPts);
    for (auto point = ends.rbegin(); point != ends.rend(); ++point) {
        const Clip clip{id, info.safeInPts.front(), *point};
        if (validRange(source, clip, *rate)) {
            auto next = project_;
            insertClip(next, clip, slot, alternative);
            return next;
        }
    }
    (void)source.planClip({id, info.safeInPts.front(), info.videoEndPts}, *rate);
    throw Error(u"No complete stream-copy range was found from the first safe cut"_s);
}

size_t Editor::insertSource(const QString &id, size_t slot)
{
    slot = std::min(slot, project_.clips.size());
    apply(prepareInsert(id, slot));
    return slot;
}

void Editor::remove(size_t row)
{
    auto next = project_;
    next.clips.erase(next.clips.begin() + static_cast<qsizetype>(row));
    if (next.legacySpeedPercent)
        next.legacySpeedPercent->erase(next.legacySpeedPercent->begin() + static_cast<qsizetype>(row));
    if (next.clips.empty()) {
        next.legacySpeedPercent.reset();
        if (!next.manualFps)
            next.timelineFps.reset();
    }
    apply(std::move(next));
}

size_t Editor::move(size_t row, size_t slot)
{
    auto next = project_;
    slot = std::min(slot, next.clips.size());
    const auto reorder = [row, slot](auto &entries) {
        const auto from = entries.begin() + static_cast<qsizetype>(row);
        const auto to = entries.begin() + static_cast<qsizetype>(slot);
        if (slot > row)
            std::rotate(from, from + 1, to);
        else
            std::rotate(to, from, from + 1);
    };
    reorder(next.clips);
    if (next.legacySpeedPercent)
        reorder(*next.legacySpeedPercent);
    apply(std::move(next));
    return slot > row ? slot - 1 : slot;
}

void Editor::trim(size_t row, bool in, double sourceSeconds)
{
    const auto rate = plan(project_).timelineFps.value();
    auto clip = project_.clips.at(row);
    const auto &source = index(clip.source);
    const auto &info = source.info();
    auto points = info.safeInPts;
    if (!in)
        points.push_back(info.videoEndPts);
    std::erase_if(points, [&](qint64 pts) { return in ? pts >= clip.outPts : pts <= clip.inPts; });
    sortByDistance(points, info.videoBase, sourceSeconds);
    for (const auto point : points) {
        (in ? clip.inPts : clip.outPts) = point;
        if (validRange(source, clip, rate)) {
            auto next = project_;
            next.clips[row] = clip;
            (void)plan(next);
            apply(std::move(next));
            return;
        }
    }
    throw Error(u"No safe trim point was found"_s);
}

void Editor::split(size_t row, double sourceSeconds)
{
    const auto rate = plan(project_).timelineFps.value();
    if (project_.legacySpeedPercent)
        throw Error(u"Resolve the older project's timeline FPS before splitting clips."_s);
    auto left = project_.clips.at(row);
    auto right = left;
    const auto &source = index(left.source);
    const auto &info = source.info();
    auto points = info.safeInPts;
    std::erase_if(points, [&](qint64 pts) { return pts <= left.inPts || pts >= right.outPts; });
    sortByDistance(points, info.videoBase, sourceSeconds);
    for (const auto point : points) {
        left.outPts = right.inPts = point;
        if (validRange(source, left, rate) && validRange(source, right, rate)) {
            auto next = project_;
            next.clips[row] = left;
            next.clips.insert(next.clips.begin() + static_cast<qsizetype>(row + 1), right);
            (void)plan(next);
            apply(std::move(next));
            return;
        }
    }
    throw Error(u"This clip has no safe split point inside its range"_s);
}

bool Editor::copy(size_t row)
{
    const auto &clip = project_.clips.at(row);
    const auto path = project_.sources.find(clip.source);
    if (path == project_.sources.end())
        return false;
    clipboard_ = std::pair{clip, path->second};
    return true;
}

Project Editor::preparePaste(size_t slot, std::optional<TimeBase> alternative) const
{
    auto next = project_;
    if (!clipboard_)
        return next;
    auto [clip, path] = *clipboard_;
    const auto source = next.sources.find(clip.source);
    if (source == next.sources.end() || source->second != path)
        clip.source = sourceId(next, path);
    insertClip(next, clip, slot, alternative);
    return next;
}

void Editor::paste(size_t slot)
{
    apply(preparePaste(slot));
}

void Editor::undo()
{
    if (undo_.empty())
        return;
    redo_.push_back(std::move(project_));
    project_ = std::move(undo_.back());
    undo_.pop_back();
}

void Editor::redo()
{
    if (redo_.empty())
        return;
    undo_.push_back(std::move(project_));
    project_ = std::move(redo_.back());
    redo_.pop_back();
}

} // namespace spoolcut
