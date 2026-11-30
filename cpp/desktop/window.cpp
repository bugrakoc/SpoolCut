// SPDX-License-Identifier: GPL-3.0-only
#include "window.h"
#include "preview.h"
#include "system_info.h"
#include "timeline.h"

#ifdef Q_OS_LINUX
#include "appimage_launcher.h"
#endif

#include <QAction>
#include <QApplication>
#include <QClipboard>
#include <QCloseEvent>
#include <QComboBox>
#include <QCoreApplication>
#include <QDesktopServices>
#include <QDialogButtonBox>
#include <QDir>
#include <QDragEnterEvent>
#include <QFileDialog>
#include <QFileInfo>
#include <QFontDatabase>
#include <QHBoxLayout>
#include <QKeySequence>
#include <QLabel>
#include <QListWidget>
#include <QMenuBar>
#include <QMessageBox>
#include <QMimeData>
#include <QPainter>
#include <QProgressBar>
#include <QPushButton>
#include <QRadioButton>
#include <QSignalBlocker>
#include <QSplitter>
#include <QStatusBar>
#include <QStyledItemDelegate>
#include <QToolBar>
#include <QToolButton>
#include <QUrl>
#include <QVBoxLayout>

#include <algorithm>
#include <cmath>

using namespace Qt::StringLiterals;
using spoolcut::Error;
using spoolcut::IndexedSource;
using spoolcut::PlaybackRatio;
using spoolcut::Project;
using spoolcut::TimeBase;

namespace {
constexpr auto mediaFilter = "Supported video (*.mkv *.mp4 *.mov *.MKV *.MP4 *.MOV)";
constexpr auto projectFilter = "SpoolCut projects (*.json)";

class MediaBin final : public QListWidget {
public:
    using QListWidget::QListWidget;
protected:
    QMimeData *mimeData(const QList<QListWidgetItem *> &items) const override
    {
        auto *data = new QMimeData;
        if (!items.isEmpty())
            data->setData("application/x-spoolcut-source", items.front()->data(Qt::UserRole).toString().toUtf8());
        return data;
    }
};

QString fpsLabel(TimeBase rate)
{
    return QString::number(rate.seconds(1), 'g', 6);
}

QString speedLabel(PlaybackRatio ratio)
{
    return u"%1×"_s.arg(QString::number(ratio.multiplier(), 'g', 4));
}

constexpr int mediaColorRole = Qt::UserRole + 1;
constexpr int mediaErrorRole = Qt::UserRole + 2;

class MediaRow final : public QStyledItemDelegate {
public:
    using QStyledItemDelegate::QStyledItemDelegate;

    QSize sizeHint(const QStyleOptionViewItem &option, const QModelIndex &index) const override
    {
        const auto content = index.data(Qt::DisplayRole).toString();
        auto title = option.font;
        title.setWeight(QFont::DemiBold);
        const auto nameWidth = QFontMetrics(title).horizontalAdvance(content.section(u'\n', 0, 0));
        const auto detailWidth = option.fontMetrics.horizontalAdvance(content.section(u'\n', 1));
        return {std::max(nameWidth, detailWidth) + 30, std::max(50, 2 * option.fontMetrics.height() + 16)};
    }

    void paint(QPainter *painter, const QStyleOptionViewItem &option, const QModelIndex &index) const override
    {
        auto style = option;
        initStyleOption(&style, index);
        const auto &palette = style.palette;
        const bool selected = style.state.testFlag(QStyle::State_Selected);
        const bool unavailable = index.data(mediaErrorRole).toBool();
        const bool dark = palette.base().color().lightness() < 128;
        const auto area = QRectF(style.rect.adjusted(1, 1, -1, -1));

        painter->save();
        painter->setRenderHint(QPainter::Antialiasing);
        painter->setClipRect(style.rect);
        if (unavailable) {
            painter->setPen(QPen(UnavailableMediaStyle::border, selected ? 2 : 1, Qt::DashLine));
            painter->setBrush(UnavailableMediaStyle::fill);
            painter->drawRoundedRect(area, 6, 6);
        } else {
            auto fill = selected ? palette.highlight().color() : palette.alternateBase().color();
            if (!selected && style.state.testFlag(QStyle::State_MouseOver))
                fill = dark ? fill.lighter(116) : fill.darker(104);
            const auto color = index.data(mediaColorRole).value<QColor>();
            const auto accent = dark ? color.lighter(165) : color;
            painter->setPen(Qt::NoPen);
            painter->setBrush(fill);
            painter->drawRoundedRect(area, 6, 6);
            painter->setBrush(selected ? palette.highlightedText() : QBrush(accent));
            painter->drawRoundedRect(QRectF(area.left() + 5, area.top() + 8, 3, area.height() - 16), 1.5, 1.5);
        }

        const auto row = area.adjusted(16, 0, -9, 0);
        const int width = std::max(0, static_cast<int>(row.width()));
        const auto lineHeight = style.fontMetrics.height();
        const auto content = index.data(Qt::DisplayRole).toString();
        const auto name = content.section(QLatin1Char('\n'), 0, 0);
        const auto metadata = content.section(QLatin1Char('\n'), 1);
        auto title = style.font;
        title.setWeight(QFont::DemiBold);
        painter->setFont(title);
        painter->setPen(unavailable ? QColor(Qt::white)
                                    : selected ? palette.highlightedText().color() : palette.text().color());
        painter->drawText(QRectF(row.left(), row.center().y() - lineHeight - 1, row.width(), lineHeight),
                          Qt::AlignVCenter, painter->fontMetrics().elidedText(name, Qt::ElideRight, width));
        painter->setFont(style.font);
        painter->setPen(unavailable ? UnavailableMediaStyle::detail
                                    : selected ? palette.highlightedText().color()
                                               : palette.color(QPalette::PlaceholderText));
        painter->drawText(QRectF(row.left(), row.center().y() + 1, row.width(), lineHeight),
                          Qt::AlignVCenter, painter->fontMetrics().elidedText(metadata, Qt::ElideRight, width));
        painter->restore();
    }
};

QLabel *panelHeading(const QString &title, QWidget *parent)
{
    auto *label = new QLabel(title, parent);
    auto font = label->font();
    font.setWeight(QFont::DemiBold);
    label->setFont(font);
    return label;
}

QToolButton *actionButton(QAction *action, QWidget *parent, const QString &label = {})
{
    auto *button = new QToolButton(parent);
    if (!label.isEmpty())
        action->setIconText(label);
    button->setDefaultAction(action);
    button->setToolButtonStyle(Qt::ToolButtonTextOnly);
    if (!label.isEmpty()) {
        button->setAccessibleName(action->text());
        button->setToolTip(action->text());
    }
    return button;
}

double seconds(qint64 time) { return static_cast<double>(time) / 1'000'000; }

qint64 timelineTime(double time, qint64 end)
{
    const auto micros = std::round(static_cast<long double>(time) * 1'000'000);
    if (micros >= static_cast<long double>(end))
        return end;
    return micros <= 0 ? 0 : static_cast<qint64>(micros);
}

QString timecode(qint64 micros)
{
    const auto ms = micros / 1'000;
    const auto whole = ms / 1'000;
    return u"%1:%2:%3.%4"_s.arg(whole / 3600, 2, 10, QLatin1Char('0'))
                           .arg(whole / 60 % 60, 2, 10, QLatin1Char('0'))
                           .arg(whole % 60, 2, 10, QLatin1Char('0'))
                           .arg(ms % 1000, 3, 10, QLatin1Char('0'));
}

QString errorText(const std::exception &error) { return QString::fromUtf8(error.what()); }
}

Window::Window()
    : preview_(new Preview(this)), timeline_(new Timeline(this)), media_(new MediaBin(this)),
      progress_(new QProgressBar(this)), clock_(new QLabel(this)), clipInfo_(new QLabel(this))
{
    setAcceptDrops(true);
    resize(960, 660);
    media_->setAccessibleName(tr("Media bin"));
    media_->setFrameShape(QFrame::NoFrame);
    media_->setSpacing(2);
    media_->setMouseTracking(true);
    media_->setHorizontalScrollMode(QAbstractItemView::ScrollPerPixel);
    media_->setItemDelegate(new MediaRow(media_));
    media_->setDragEnabled(true);
    media_->setDragDropMode(QAbstractItemView::DragOnly);
    media_->setDefaultDropAction(Qt::CopyAction);
    clock_->setFont(QFontDatabase::systemFont(QFontDatabase::FixedFont));

    auto *file = menuBar()->addMenu(tr("&File"));
    auto *fresh = file->addAction(tr("&New project"), QKeySequence::New, this, [this] {
        if (confirmDiscard())
            clear();
    });
    auto *open = file->addAction(tr("&Open project…"), QKeySequence::Open, this, [this] {
        if (!confirmDiscard())
            return;
        const auto path = QFileDialog::getOpenFileName(this, tr("Open project"), {}, tr(projectFilter));
        if (!path.isEmpty())
            openProject(path);
    });
    auto *save = file->addAction(tr("&Save project"), QKeySequence::Save, this, [this] { pickSave(false); });
    auto *saveAs = file->addAction(tr("Save project &as…"), QKeySequence::SaveAs, this, [this] { pickSave(true); });
    auto *import = file->addAction(tr("&Import media…"), QKeySequence("Ctrl+I"), this, [this] {
        importFiles(QFileDialog::getOpenFileNames(this, tr("Import media"), {}, tr(mediaFilter)));
    });
    relink_ = file->addAction(tr("&Relink source…"), this, &Window::pickRelink);
    export_ = file->addAction(tr("&Export…"), QKeySequence("Ctrl+E"), this, &Window::pickExport);
    cancelAction_ = file->addAction(tr("Cancel operation"), this, &Window::cancelJob);
    file->addAction(tr("E&xit"), QKeySequence::Quit, this, &Window::close);
    projectActions_ = {fresh, open, save, saveAs, import};

    auto *editMenu = menuBar()->addMenu(tr("&Edit"));
    append_ = editMenu->addAction(tr("Append selected source"), this, [this] { insert(selectedSource(), clipCount()); });
    append_->setObjectName(u"appendSource"_s);
    split_ = editMenu->addAction(tr("&Split at playhead"), QKeySequence(Qt::Key_S), this, &Window::split);
    remove_ = editMenu->addAction(tr("&Remove clip"), QKeySequence(Qt::Key_Delete), this, &Window::remove);
    cut_ = editMenu->addAction(tr("Cut clip"), QKeySequence::Cut, this, [this] { clipboard(true); });
    copy_ = editMenu->addAction(tr("Copy clip"), QKeySequence::Copy, this, [this] { clipboard(false); });
    paste_ = editMenu->addAction(tr("Paste clip"), QKeySequence::Paste, this, &Window::paste);
    undo_ = editMenu->addAction(tr("Undo"), QKeySequence::Undo, this, [this] { history(false); });
    redo_ = editMenu->addAction(tr("Redo"), QKeySequence("Ctrl+Shift+Z"), this, [this] { history(true); });
    editMenu->addAction(tr("Move clip left"), QKeySequence("Ctrl+Left"), this, [this] {
        if (selected_ && *selected_ > 0)
            move(*selected_, *selected_ - 1);
    });
    editMenu->addAction(tr("Move clip right"), QKeySequence("Ctrl+Right"), this, [this] {
        if (selected_ && *selected_ + 1 < clipCount())
            move(*selected_, *selected_ + 2);
    });
    editMenu->addAction(tr("Cancel timeline drag"), QKeySequence(Qt::Key_Escape), timeline_, &Timeline::cancelDrag);

    auto *playback = menuBar()->addMenu(tr("&Playback"));
    play_ = playback->addAction(tr("Play"), QKeySequence(Qt::Key_Space), this, &Window::togglePlayback);
    playback->addAction(tr("Previous safe keyframe"), QKeySequence(Qt::Key_Left), this, [this] { keyframe(false); });
    playback->addAction(tr("Next safe keyframe"), QKeySequence(Qt::Key_Right), this, [this] { keyframe(true); });
    auto *view = menuBar()->addMenu(tr("&View"));
    auto *out = view->addAction(tr("Zoom out"), QKeySequence(Qt::Key_Minus), this, [this] { timeline_->zoom(1 / 1.5); });
    auto *in = view->addAction(tr("Zoom in"), QKeySequence(Qt::Key_Plus), this, [this] { timeline_->zoom(1.5); });
    out->setShortcuts({QKeySequence(Qt::Key_Minus), QKeySequence::ZoomOut});
    in->setShortcuts({QKeySequence(Qt::Key_Plus), QKeySequence(Qt::Key_Equal), QKeySequence::ZoomIn});
    auto *fit = view->addAction(tr("Fit timeline"), this, [this] { timeline_->fit(); });

    auto *help = menuBar()->addMenu(tr("&Help"));
    const auto repository = QStringLiteral("https://github.com/bugrakoc/SpoolCut");
    const auto helpLink = [this, help, &repository](const QString &label, const QString &path) {
        help->addAction(label, this, [this, url = QUrl(repository + path)] {
#ifdef Q_OS_LINUX
            const bool opened = openDesktopUrl(url);
#else
            const bool opened = QDesktopServices::openUrl(url);
#endif
            if (!opened)
                QMessageBox::warning(this, tr("Open link"), tr("Could not open the default browser."));
        });
    };
    helpLink(tr("&Documentation"), QStringLiteral("#readme"));
    help->addAction(tr("&System Information"), this, [this] { showSystemInformation(this, preview_); });
    help->addSeparator();
    helpLink(tr("Report a &Bug"), QStringLiteral("/issues/new/choose"));
    const auto revision = QStringLiteral(SPOOLCUT_BUILD_REVISION);
    const auto docsRef = revision.isEmpty() ? QStringLiteral("main") : revision;
    helpLink(tr("Submit a &Compatibility Report"),
             QStringLiteral("/blob/%1/docs/TESTING.md#submit-a-compatibility-report").arg(docsRef));
    helpLink(tr("&GitHub Repository"), {});
    help->addSeparator();
    help->addAction(tr("&About SpoolCut"), this, [this] {
        QMessageBox::about(this, tr("About SpoolCut"),
                           tr("SpoolCut %1").arg(QCoreApplication::applicationVersion()));
    });

    auto *toolbar = addToolBar(tr("Project controls"));
    toolbar->setMovable(false);
    toolbar->setToolButtonStyle(Qt::ToolButtonTextOnly);
    fresh->setIconText(tr("New"));
    open->setIconText(tr("Open…"));
    save->setIconText(tr("Save"));
    toolbar->addActions({fresh, open, save});
    auto *spacer = new QWidget(toolbar);
    spacer->setSizePolicy(QSizePolicy::Expanding, QSizePolicy::Preferred);
    toolbar->addWidget(spacer);
    toolbar->addAction(cancelAction_);
    auto *exportButton = actionButton(export_, toolbar, tr("Export…"));
    exportButton->setStyleSheet(QStringLiteral(
        "QToolButton { color: palette(highlighted-text); background: palette(highlight); "
        "border-radius: 5px; padding: 4px 12px; margin: 2px 6px; } "
        "QToolButton:disabled { color: palette(placeholder-text); background: palette(button); }"));
    toolbar->addWidget(exportButton);

    auto *upper = new QSplitter(Qt::Horizontal, this);
    upper->setHandleWidth(7);
    auto *bin = new QWidget(upper);
    auto *binLayout = new QVBoxLayout(bin);
    binLayout->setContentsMargins(12, 8, 8, 6);
    binLayout->setSpacing(8);
    auto *binHeader = new QHBoxLayout;
    binHeader->addWidget(panelHeading(tr("Media bin"), bin), 1);
    binHeader->addWidget(actionButton(import, bin, tr("Import…")));
    binLayout->addLayout(binHeader);
    binLayout->addWidget(media_, 1);
    auto *binControls = new QHBoxLayout;
    binControls->addWidget(actionButton(append_, bin, tr("Add to timeline")));
    binControls->addWidget(actionButton(relink_, bin, tr("Relink…")));
    binControls->addStretch();
    binLayout->addLayout(binControls);

    auto *monitor = new QWidget(upper);
    auto *monitorLayout = new QVBoxLayout(monitor);
    monitorLayout->setContentsMargins(7, 8, 12, 6);
    monitorLayout->setSpacing(6);
    monitorLayout->addWidget(preview_, 1);
    auto *transport = new QHBoxLayout;
    auto *playButton = actionButton(play_, monitor);
    playButton->setMinimumWidth(68);
    transport->addWidget(playButton);
    transport->addStretch();
    transport->addWidget(clock_);
    monitorLayout->addLayout(transport);
    upper->addWidget(bin);
    upper->addWidget(monitor);
    upper->setSizes({250, 710});
    upper->setStretchFactor(1, 1);
    upper->setChildrenCollapsible(false);

    auto *layout = new QSplitter(Qt::Vertical, this);
    layout->setHandleWidth(7);
    layout->setStyleSheet(QStringLiteral("QSplitter::handle { background: palette(window); }"));
    auto *sequence = new QWidget(layout);
    auto *sequenceLayout = new QVBoxLayout(sequence);
    sequenceLayout->setContentsMargins(12, 6, 12, 5);
    sequenceLayout->setSpacing(6);
    auto *sequenceHeader = new QHBoxLayout;
    sequenceHeader->addWidget(panelHeading(tr("Timeline"), sequence));
    sequenceHeader->addWidget(clipInfo_, 1);
    fps_ = new QComboBox(sequence);
    fps_->setObjectName(u"timelineFps"_s);
    fps_->setAccessibleName(tr("Timeline frame rate"));
    fps_->setToolTip(tr("Choose the fixed nominal frame rate for this timeline."));
    sequenceHeader->addWidget(fps_);
    connect(fps_, &QComboBox::activated, this, &Window::pickFps);
    sequenceHeader->addWidget(actionButton(split_, sequence, tr("Split")));
    sequenceHeader->addWidget(actionButton(undo_, sequence));
    sequenceHeader->addWidget(actionButton(redo_, sequence));
    sequenceHeader->addSpacing(8);
    sequenceHeader->addWidget(actionButton(out, sequence, tr("−")));
    sequenceHeader->addWidget(actionButton(fit, sequence, tr("Fit")));
    sequenceHeader->addWidget(actionButton(in, sequence, tr("+")));
    sequenceLayout->addLayout(sequenceHeader);
    sequenceLayout->addWidget(timeline_, 1);
    layout->insertWidget(0, upper);
    layout->addWidget(sequence);
    layout->setStretchFactor(0, 1);
    layout->setChildrenCollapsible(false);
    setCentralWidget(layout);

    progress_->setMaximumWidth(155);
    progress_->hide();
    auto *status = statusBar();
    status->addPermanentWidget(progress_);
    auto *copyStatus = new QAction(tr("Copy status message"), status);
    copyStatus->setEnabled(!status->currentMessage().isEmpty());
    status->addAction(copyStatus);
    status->setContextMenuPolicy(Qt::ActionsContextMenu);
    connect(status, &QStatusBar::messageChanged, copyStatus, [copyStatus](const QString &message) {
        copyStatus->setEnabled(!message.isEmpty());
    });
    connect(copyStatus, &QAction::triggered, status, [status] {
        QApplication::clipboard()->setText(status->currentMessage());
    });

    connect(media_, &QListWidget::currentItemChanged, this, &Window::controls);
    connect(media_, &QListWidget::itemDoubleClicked, this, [this] { insert(selectedSource(), clipCount()); });
    connect(timeline_, &Timeline::scrubbed, this, &Window::scrub);
    connect(timeline_, &Timeline::selected, this, &Window::select);
    connect(timeline_, &Timeline::moved, this, &Window::move);
    connect(timeline_, &Timeline::trimmed, this, &Window::trim);
    connect(timeline_, &Timeline::sourceDropped, this, &Window::insert);
    connect(preview_, &Preview::rendererChanged, statusBar(), [this](const QString &renderer) {
        statusBar()->showMessage(renderer);
        qInfo().noquote() << renderer;
    });
    connect(preview_, &Preview::failed, this, [this](const QString &message) {
        if (current_ && handleMissingSource(*current_))
            return;
        current_.reset();
        setPlaying(false);
        report(message);
    });
    connect(preview_, &Preview::positionChanged, this, [this](double sourceTime) {
        if (!playing_ || !current_ || !std::isfinite(sourceTime))
            return;
        const auto &segment = segments_[*current_];
        positionUs_ = segment.startUs + timelineTime(segment.timelineOffset(sourceTime), segment.endUs - segment.startUs);
        timeline_->setPosition(seconds(positionUs_), true);
        updateClock();
    });
    connect(preview_, &Preview::ended, this, &Window::advance);
    controls();
}

Window::~Window()
{
    if (cancel_)
        cancel_->store(true, std::memory_order_relaxed);
    if (worker_.joinable())
        worker_.join();
}

void Window::report(const QString &message)
{
    statusBar()->showMessage(message);
    emit problem(message);
}

bool Window::handleMissingSource(size_t row)
{
    const auto path = segments_[row].path;
    if (QFileInfo::exists(path))
        return false;
    const auto message = tr("%1 is missing. Use Relink to locate it.").arg(QFileInfo(path).fileName());
    editor_.setIndex(path, message);
    refresh();
    select(row);
    report(message);
    return true;
}

bool Window::confirmDiscard()
{
    if (!editor_.dirty())
        return true;
    const auto choice = QMessageBox::warning(this, tr("Unsaved project"),
                                             tr("Save changes to this project?"),
                                             QMessageBox::Save | QMessageBox::Discard | QMessageBox::Cancel,
                                             QMessageBox::Save);
    return choice == QMessageBox::Discard || (choice == QMessageBox::Save && pickSave(false));
}

bool Window::pickSave(bool saveAs)
{
    auto path = editor_.path();
    if (saveAs || path.isEmpty()) {
        if (path.isEmpty())
            path = u"Untitled.spoolcut.json"_s;
        path = QFileDialog::getSaveFileName(this, tr("Save project"), path, tr(projectFilter));
    }
    return !path.isEmpty() && saveProject(path);
}

bool Window::saveProject(const QString &path)
{
    try {
        editor_.save(path);
        controls();
        statusBar()->showMessage(tr("Saved %1").arg(QFileInfo(path).fileName()));
        return true;
    } catch (const std::exception &error) {
        report(errorText(error));
        return false;
    }
}

bool Window::openProject(const QString &path)
{
    if (cancel_)
        return false;
    try {
        editor_.open(path);
        selected_.reset();
        positionUs_ = 0;
        timeline_->setClips({});
        QStringList paths;
        for (const auto &[id, source] : editor_.project().sources)
            paths.append(source);
        startIndex(std::move(paths), IndexIntent::Open);
        refresh();
        return true;
    } catch (const std::exception &error) {
        report(errorText(error));
        return false;
    }
}

void Window::importFiles(const QStringList &paths, bool append)
{
    if (cancel_)
        return;
    QStringList absolute;
    for (const auto &path : paths)
        absolute.append(spoolcut::resolveProjectSource({}, path));
    startIndex(std::move(absolute), append ? IndexIntent::Append : IndexIntent::Import);
}

void Window::pickRelink()
{
    if (const auto id = selectedSource(); !id.isEmpty()) {
        const auto path = QFileDialog::getOpenFileName(this, tr("Locate source file"), {}, tr(mediaFilter));
        if (!path.isEmpty())
            relinkSource(id, path);
    }
}

void Window::relinkSource(const QString &id, const QString &path)
{
    if (editor_.project().sources.contains(id))
        startIndex({spoolcut::resolveProjectSource({}, path)}, IndexIntent::Relink, id);
}

void Window::startIndex(QStringList paths, IndexIntent intent, const QString &id)
{
    if (paths.isEmpty() || cancel_)
        return;
    paths.removeDuplicates();
    cancel_ = std::make_shared<spoolcut::Cancel>(false);
    setPlaying(false);
    controls();
    progress_->setRange(0, 0);
    progress_->show();
    statusBar()->showMessage(tr("Inspecting %1 source file(s)…").arg(paths.size()));
    worker_ = std::jthread([this, paths = std::move(paths), intent, id, cancel = cancel_] {
        Results results;
        for (const auto &path : paths) {
            if (cancel->load(std::memory_order_relaxed))
                break;
            try {
                results.emplace_back(path, IndexedSource::open(path, *cancel));
            } catch (const std::exception &error) {
                results.emplace_back(path, errorText(error));
            }
        }
        QMetaObject::invokeMethod(this, [this, results = std::move(results), intent, id]() mutable {
            finishIndex(std::move(results), intent, id);
        }, Qt::QueuedConnection);
    });
}

void Window::finishIndex(Results results, IndexIntent intent, const QString &id)
{
    const bool cancelled = cancel_->load(std::memory_order_relaxed);
    finishJob();
    QStringList added;
    QStringList errors;
    if (!cancelled || intent == IndexIntent::Open) {
        for (auto &[path, result] : results) {
            if (const auto *problem = std::get_if<QString>(&result))
                errors.append(*problem);
            else
                added.append(path);
            if (intent == IndexIntent::Relink) {
                if (const auto *source = std::get_if<IndexedSource>(&result)) {
                    try {
                        editor_.relink(id, path, *source);
                    } catch (const std::exception &error) {
                        errors.append(errorText(error));
                    }
                }
            } else {
                editor_.setIndex(path, std::move(result));
            }
        }
        if (intent == IndexIntent::Import || intent == IndexIntent::Append)
            editor_.import(added);
    }
    if (intent == IndexIntent::Append && !cancelled) {
        for (const auto &path : added) {
            for (const auto &[sourceId, sourcePath] : editor_.project().sources) {
                if (sourcePath != path)
                    continue;
                // insertSource replaces the project snapshot, so take the ID before the edit.
                const auto source = sourceId;
                try {
                    const auto slot = clipCount();
                    addClip(slot, [&](auto alternative) { return editor_.prepareInsert(source, slot, alternative); },
                            editor_.index(source).info().nominalFrameRate);
                } catch (const std::exception &error) {
                    errors.append(errorText(error));
                }
                break;
            }
        }
    }
    if (intent == IndexIntent::Open) {
        try {
            editor_.migrateLegacy();
        } catch (const std::exception &error) {
            errors.append(errorText(error));
        }
    }
    refresh();
    if (cancelled)
        statusBar()->showMessage(tr("Source inspection cancelled."));
    else if (!errors.isEmpty())
        report(errors.front());
    else
        statusBar()->showMessage(tr("Source files ready."));
    if (!cancelled) {
        for (const auto &path : added)
            emit imported(path);
    }
    emit idle();
}

void Window::finishJob()
{
    if (worker_.joinable())
        worker_.join();
    cancel_.reset();
    progress_->hide();
    controls();
}

void Window::cancelJob()
{
    if (cancel_) {
        cancel_->store(true, std::memory_order_relaxed);
        cancelAction_->setEnabled(false);
        statusBar()->showMessage(tr("Cancelling…"));
    }
}

void Window::refreshFps()
{
    const QSignalBlocker block(fps_);
    const auto &project = editor_.project();
    const auto rate = project.timelineFps;
    fps_->clear();
    fps_->addItem(rate && !project.manualFps ? tr("Auto · %1 fps").arg(fpsLabel(*rate)) : tr("Auto FPS"));
    if (rate && !project.manualFps)
        fps_->setItemData(0, rate->fraction(), Qt::ToolTipRole);
    auto presets = spoolcut::timelineFpsPresets();
    if (rate && std::find(presets.begin(), presets.end(), *rate) == presets.end())
        presets.push_back(*rate);
    for (const auto preset : presets) {
        const auto item = fps_->count();
        fps_->addItem(tr("%1 fps").arg(fpsLabel(preset)), QVariantList{preset.numerator, preset.denominator});
        fps_->setItemData(item, preset.fraction(), Qt::ToolTipRole);
        if (project.manualFps && preset == rate)
            fps_->setCurrentIndex(item);
    }
}

bool Window::confirmFps(const Project &next, const QString &reason, std::optional<size_t> inserted)
{
    const auto old = editor_.plan(editor_.project());
    const auto proposed = editor_.plan(next);
    auto text = tr("Change timeline from %1 fps (%2) to %3 fps (%4)?")
        .arg(fpsLabel(*old.timelineFps), old.timelineFps->fraction(),
             fpsLabel(*proposed.timelineFps), proposed.timelineFps->fraction());
    if (inserted) {
        const auto &entry = proposed.clips.at(*inserted);
        const auto *result = editor_.indexResult(next.sources.at(entry.clip.source));
        const auto *source = result ? std::get_if<IndexedSource>(result) : nullptr;
        if (source && source->info().nominalFrameRate) {
            const auto rate = *source->info().nominalFrameRate;
            text.prepend(tr("Incoming source: %1 fps (%2).\n\n").arg(fpsLabel(rate), rate.fraction()));
        }
    }
    if (!reason.isEmpty())
        text.prepend(reason + u"\n\n"_s);
    QStringList changes;
    for (size_t i = 0; i < old.clips.size(); ++i) {
        const auto &before = old.clips[i];
        const auto &after = proposed.clips[i + (inserted && i >= *inserted ? 1 : 0)];
        changes.append(tr("Clip %1 (%2) — %3 to %4, %5 s to %6 s").arg(i + 1)
            .arg(QFileInfo(next.sources.at(after.clip.source)).fileName(), speedLabel(before.speed), speedLabel(after.speed),
                 QString::number(seconds(before.durationUs), 'f', 6), QString::number(seconds(after.durationUs), 'f', 6)));
    }
    if (inserted) {
        const auto &clip = proposed.clips.at(*inserted);
        changes.append(tr("Incoming clip — %1, %2 s").arg(speedLabel(clip.speed),
                       QString::number(seconds(clip.durationUs), 'f', 6)));
    }
    QMessageBox dialog(QMessageBox::Question, tr("Change timeline FPS"), text,
                       QMessageBox::Yes | QMessageBox::Cancel, this);
    dialog.setTextFormat(Qt::PlainText);
    dialog.setDefaultButton(QMessageBox::Cancel);
    dialog.setInformativeText(tr("Timeline duration changes from %1 s to %2 s. Selected source frames stay the same.")
        .arg(QString::number(seconds(old.durationUs), 'f', 6), QString::number(seconds(proposed.durationUs), 'f', 6)));
    if (!changes.isEmpty())
        dialog.setDetailedText(changes.join(u'\n'));
    return dialog.exec() == QMessageBox::Yes;
}

void Window::pickFps(int item)
{
    if (cancel_)
        return;
    const auto data = fps_->itemData(item).toList();
    const auto rate = data.size() == 2
        ? std::optional{TimeBase{data[0].toInt(), data[1].toInt()}} : std::nullopt;
    edit([&] {
        auto next = editor_.prepareFps(rate);
        if (next.clips.empty() || next.timelineFps == editor_.project().timelineFps || confirmFps(next))
            editor_.apply(std::move(next));
    });
    refreshFps();
}

bool Window::addClip(size_t slot, const std::function<Project(std::optional<TimeBase>)> &prepare,
                     std::optional<TimeBase> incoming)
{
    try {
        editor_.apply(prepare({}));
        return true;
    } catch (const Error &error) {
        const auto rate = editor_.project().timelineFps;
        if (!rate || editor_.project().clips.empty())
            throw;
        auto alternatives = spoolcut::timelineFpsPresets();
        std::stable_sort(alternatives.begin(), alternatives.end(), [&](const auto lhs, const auto rhs) {
            return std::abs(lhs.seconds(1) - rate->seconds(1)) < std::abs(rhs.seconds(1) - rate->seconds(1));
        });
        if (incoming)
            alternatives.insert(alternatives.begin(), *incoming);
        for (const auto alternative : alternatives) {
            if (alternative == *rate)
                continue;
            std::optional<Project> next;
            try {
                next = prepare(alternative);
            } catch (const Error &) {
                continue;
            }
            if (!confirmFps(*next, errorText(error), slot))
                return false;
            editor_.apply(std::move(*next));
            return true;
        }
        throw;
    }
}

void Window::pickExport()
{
    if (cancel_ || segments_.empty())
        return;
    try {
        const auto &clips = editor_.project().clips;
        const auto &reference = editor_.index(clips.front().source);
        const auto plan = editor_.plan(editor_.project());

        QDialog dialog(this);
        dialog.setWindowTitle(tr("Export format"));
        auto *layout = new QVBoxLayout(&dialog);
        if (plan.videoPromotion) {
            auto *summary = new QLabel(tr("%1 → %2. Compressed pictures are copied without re-encoding.")
                .arg(plan.videoPromotion->originalDeclarations.join(u", "_s), plan.videoPromotion->outputDeclaration), &dialog);
            summary->setTextFormat(Qt::PlainText);
            summary->setWordWrap(true);
            layout->addWidget(summary);
        }
        std::vector<std::pair<QRadioButton *, spoolcut::ExportFormat>> choices;
        const spoolcut::Cancel cancel{false};
        bool available = false;
        for (auto format : spoolcut::exportFormats(reference.info(), cancel)) {
            auto *radio = new QRadioButton(tr("%1 (.%2)").arg(format.name, format.extension), &dialog);
            layout->addWidget(radio);
            if (!format.unavailableReason.isEmpty()) {
                radio->setEnabled(false);
                auto *reason = new QLabel(format.unavailableReason, &dialog);
                reason->setWordWrap(true);
                layout->addWidget(reason);
            } else if (!available) {
                radio->setChecked(true);
                available = true;
            }
            choices.emplace_back(radio, std::move(format));
        }
        auto *buttons = new QDialogButtonBox(QDialogButtonBox::Ok | QDialogButtonBox::Cancel, &dialog);
        connect(buttons, &QDialogButtonBox::accepted, &dialog, &QDialog::accept);
        connect(buttons, &QDialogButtonBox::rejected, &dialog, &QDialog::reject);
        buttons->button(QDialogButtonBox::Ok)->setEnabled(available);
        layout->addWidget(buttons);
        if (dialog.exec() != QDialog::Accepted)
            return;

        for (const auto &[radio, format] : choices) {
            if (!radio->isChecked())
                continue;
            const auto filter = tr("%1 (*.%2)").arg(format.name, format.extension);
            QFileDialog picker(this, tr("Export timeline"), {}, filter);
            picker.setAcceptMode(QFileDialog::AcceptSave);
            picker.setOption(QFileDialog::DontConfirmOverwrite);
            picker.setDefaultSuffix(format.extension);
            picker.selectFile(u"SpoolCut.%1"_s.arg(format.extension));
            if (picker.exec() == QDialog::Accepted && !picker.selectedFiles().isEmpty()) {
                const auto path = picker.selectedFiles().front();
                if (QFileInfo(path).suffix().compare(format.extension, Qt::CaseInsensitive) != 0)
                    throw Error(tr("Use the .%1 extension for the selected export format.").arg(format.extension));
                startExport(path);
            }
            break;
        }
    } catch (const std::exception &error) {
        report(errorText(error));
    }
}

void Window::startExport(const QString &path)
{
    if (cancel_ || segments_.empty())
        return;
    cancel_ = std::make_shared<spoolcut::Cancel>(false);
    setPlaying(false);
    controls();
    progress_->show();
    progress({spoolcut::ExportStage::Planning});
    worker_ = std::jthread([this, path, project = editor_.project(), cancel = cancel_] {
        QString failure;
        std::optional<spoolcut::CodecPromotion> promotion;
        try {
            promotion = spoolcut::exportProject(project, {}, path, *cancel, [this](spoolcut::ExportProgress value) {
                QMetaObject::invokeMethod(this, [this, value] { progress(value); }, Qt::QueuedConnection);
            });
        } catch (const std::exception &error) {
            failure = errorText(error);
        }
        QMetaObject::invokeMethod(this, [this, path, failure, promotion] {
            finishJob();
            if (failure.isEmpty()) {
                const auto name = QFileInfo(path).fileName();
                statusBar()->showMessage(promotion
                    ? tr("Exported %1 (%2 → %3)").arg(name, promotion->originalDeclarations.join(u", "_s),
                                                      promotion->outputDeclaration)
                    : tr("Exported %1").arg(name));
                emit exported(path);
            } else {
                report(failure);
            }
            emit idle();
        }, Qt::QueuedConnection);
    });
}

void Window::progress(spoolcut::ExportProgress value)
{
    if (!cancel_ || cancel_->load(std::memory_order_relaxed))
        return;
    progress_->setRange(0, 0);
    switch (value.stage) {
    case spoolcut::ExportStage::Planning:
        statusBar()->showMessage(tr("Checking timeline and stream compatibility…"));
        break;
    case spoolcut::ExportStage::Copying:
        if (value.total != 0) {
            progress_->setRange(0, 100);
            progress_->setValue(static_cast<int>(100.0 * static_cast<double>(value.completed)
                                                  / static_cast<double>(value.total)));
        }
        statusBar()->showMessage(tr("Copying %1 of %2 clips…").arg(value.completed).arg(value.total));
        break;
    case spoolcut::ExportStage::Joining:
        statusBar()->showMessage(tr("Joining copied packets…"));
        break;
    case spoolcut::ExportStage::Verifying:
        statusBar()->showMessage(tr("Verifying the export…"));
        break;
    }
}

QString Window::selectedSource() const
{
    if (const auto *item = media_->currentItem())
        return item->data(Qt::UserRole).toString();
    return {};
}

void Window::refresh()
{
    const auto sourceSelection = selectedSource();
    const QSignalBlocker block(media_);
    std::map<QString, QColor> clipColors;
    int row = 0;
    for (const auto &[id, path] : editor_.project().sources) {
        const auto color = sourceColor(static_cast<size_t>(row));
        clipColors.emplace(id, color);
        const auto name = QFileInfo(path).fileName();
        const auto *result = editor_.indexResult(path);
        auto detail = tr("Awaiting inspection");
        auto tooltip = path;
        if (result) {
            if (const auto *source = std::get_if<IndexedSource>(result)) {
                const auto &info = source->info();
                auto rate = info.nominalFrameRate ? tr("%1 fps").arg(fpsLabel(*info.nominalFrameRate))
                                                  : tr("Unknown nominal FPS");
                if (info.timing == spoolcut::FrameTiming::Variable)
                    rate += tr(" nominal · VFR");
                else if (info.timing == spoolcut::FrameTiming::Irregular)
                    rate += tr(" nominal · irregular timing");
                if (info.averageFrameRate && info.timing != spoolcut::FrameTiming::Constant)
                    tooltip += tr("\nMeasured average FPS: %1").arg(fpsLabel(*info.averageFrameRate));
                const auto size = info.resolution.isValid()
                                      ? tr("%1 × %2").arg(info.resolution.width()).arg(info.resolution.height())
                                      : tr("Unknown resolution");
                detail = tr("%1 · %2 / %3 · %4").arg(size, info.videoCodec.toUpper(), info.audioLabel(), rate);
                tooltip += u"\n"_s + detail;
            } else {
                detail = QFileInfo::exists(path) ? tr("Unavailable") : tr("Missing file");
                tooltip += u"\n"_s + std::get<QString>(*result);
            }
        }
        while (const auto *previous = media_->item(row)) {
            if (previous->data(Qt::UserRole).toString() >= id)
                break;
            delete media_->takeItem(row);
        }
        auto *item = media_->item(row);
        if (!item || item->data(Qt::UserRole).toString() != id) {
            item = new QListWidgetItem;
            media_->insertItem(row, item);
        }
        item->setText(tr("%1\n%2").arg(name, detail));
        item->setToolTip(tooltip);
        item->setData(Qt::UserRole, id);
        item->setData(mediaColorRole, color);
        item->setData(mediaErrorRole, result && std::holds_alternative<QString>(*result));
        if (id == sourceSelection)
            media_->setCurrentItem(item);
        ++row;
    }
    while (media_->count() > row)
        delete media_->takeItem(row);
    if (media_->currentRow() < 0 && media_->count() > 0)
        media_->setCurrentRow(0);

    refreshFps();
    setPlaying(false);
    current_.reset();
    segments_.clear();
    try {
        segments_ = editor_.segments();
    } catch (const std::exception &error) {
        statusBar()->showMessage(errorText(error));
    }
    const bool timed = clipCount() == segments_.size();
    std::vector<PreviewClip> clips;
    double knownDuration = 0;
    size_t knownCount = 0;
    bool checkingSources = false;
    bool missingMedia = false;
    const auto &project = editor_.project();
    for (size_t i = 0; i < project.clips.size(); ++i) {
        const auto &clip = project.clips[i];
        const auto source = project.sources.find(clip.source);
        const auto name = source == project.sources.end() ? clip.source : QFileInfo(source->second).fileName();
        const auto color = clipColors.contains(clip.source) ? clipColors.at(clip.source) : QColor{};
        PreviewClip view{name, 0, {}, color};
        if (timed) {
            const auto &segment = segments_[i];
            view.duration = seconds(segment.endUs - segment.startUs);
            if (segment.speed != PlaybackRatio{}) {
                const auto &info = editor_.index(clip.source).info();
                const auto rate = *info.nominalFrameRate;
                const auto target = segment.timelineFps;
                view.retiming = tr("%1 → %2 fps · %3").arg(fpsLabel(rate), fpsLabel(target), speedLabel(segment.speed));
                view.timingDetail = tr("%1\nNominal FPS: %2 → %3\nExact playback speed: %4×")
                    .arg(name, rate.fraction(), target.fraction(), segment.speed.fraction());
                if (info.timing != spoolcut::FrameTiming::Constant) {
                    view.retiming += tr(" · Variable timing");
                    view.timingDetail += tr("\nSource frame intervals scale with playback speed.");
                }
            }
            view.safeOffsets.reserve(segment.safePoints.size());
            for (const auto time : segment.safePoints)
                view.safeOffsets.push_back(seconds(time - segment.startUs));
        } else {
            try {
                const auto &indexed = editor_.index(clip.source);
                const auto rate = project.timelineFps ? project.timelineFps : indexed.info().nominalFrameRate;
                if (!rate)
                    throw Error(u"No nominal FPS"_s);
                view.duration = seconds(indexed.planClip(clip, *rate).durationUs);
                knownDuration += view.duration;
                ++knownCount;
            } catch (const Error &) {
                if (source == project.sources.end()) {
                    view.unavailable = tr("Unknown source");
                } else if (!QFileInfo::exists(source->second)) {
                    view.unavailable = tr("Missing media");
                    missingMedia = true;
                } else if (!editor_.indexResult(source->second) && cancel_) {
                    view.unavailable = tr("Checking media…");
                    checkingSources = true;
                } else {
                    view.unavailable = tr("Unavailable media");
                }
            }
        }
        clips.push_back(std::move(view));
    }
    if (!timed) {
        const auto placeholder = knownCount == 0 ? 1.0 : knownDuration / static_cast<double>(knownCount);
        for (auto &clip : clips) {
            if (!clip.unavailable.isEmpty())
                clip.duration = placeholder;
        }
    }
    if (selected_ && *selected_ >= clipCount())
        selected_.reset();
    QString timingProblem;
    if (!timed) {
        timingProblem = checkingSources ? tr("Checking media…")
                                        : tr("Relink unavailable media to restore timeline timing");
    }
    timeline_->setClips(std::move(clips), timingProblem);
    timeline_->setSelected(selected_);
    if (!segments_.empty() && !cancel_) {
        seek(positionUs_, false);
    } else {
        preview_->stop(missingMedia);
        if (clipCount() == 0)
            positionUs_ = 0;
    }
    controls();
}

void Window::controls()
{
    const bool ready = !cancel_;
    setWindowTitle(tr("%1[*] — SpoolCut").arg(editor_.path().isEmpty()
                                                  ? tr("Untitled") : QFileInfo(editor_.path()).fileName()));
    setWindowModified(editor_.dirty());
    for (auto *action : projectActions_)
        action->setEnabled(ready);
    const auto source = editor_.project().sources.find(selectedSource());
    const auto *index = source == editor_.project().sources.end() ? nullptr : editor_.indexResult(source->second);
    append_->setEnabled(ready && index && std::holds_alternative<IndexedSource>(*index));
    relink_->setEnabled(ready && source != editor_.project().sources.end());
    play_->setEnabled(ready && !segments_.empty());
    split_->setEnabled(ready && !segments_.empty());
    remove_->setEnabled(ready && selected_.has_value());
    cut_->setEnabled(remove_->isEnabled());
    copy_->setEnabled(remove_->isEnabled());
    paste_->setEnabled(ready && editor_.hasClipboard());
    undo_->setEnabled(ready && editor_.canUndo());
    redo_->setEnabled(ready && editor_.canRedo());
    export_->setEnabled(ready && !segments_.empty());
    cancelAction_->setVisible(!ready);
    fps_->setEnabled(ready && !editor_.project().legacySpeedPercent);
    cancelAction_->setEnabled(!ready && !cancel_->load(std::memory_order_relaxed));
    updateClock();

    const bool showCut = selected_ && *selected_ < segments_.size();
    clipInfo_->setVisible(showCut);
    if (showCut) {
        const auto &segment = segments_[*selected_];
        clipInfo_->setText(tr("In %1 s   Out %2 s").arg(segment.sourceStart, 0, 'f', 3)
                                                 .arg(segment.sourceEnd, 0, 'f', 3));
    }
}

void Window::updateClock()
{
    clock_->setVisible(!segments_.empty());
    if (!segments_.empty())
        clock_->setText(u"%1 / %2"_s.arg(timecode(positionUs_), timecode(segments_.back().endUs)));
}

void Window::edit(const std::function<void()> &operation)
{
    if (cancel_)
        return;
    try {
        operation();
        refresh();
    } catch (const std::exception &error) {
        report(errorText(error));
    }
}

void Window::insert(const QString &id, size_t slot)
{
    edit([&] {
        slot = std::min(slot, clipCount());
        if (addClip(slot, [&](auto alternative) { return editor_.prepareInsert(id, slot, alternative); },
                    editor_.index(id).info().nominalFrameRate))
            selected_ = slot;
    });
    if (selected_)
        select(*selected_);
}

void Window::select(size_t row)
{
    if (cancel_ || row >= clipCount())
        return;
    selected_ = row;
    timeline_->setSelected(row);
    if (row < segments_.size()) {
        seek(segments_[row].startUs, false);
    } else if (!timeline_->clips()[row].unavailable.isEmpty()) {
        const auto &id = editor_.project().clips[row].source;
        for (int i = 0; i < media_->count(); ++i) {
            const auto *item = media_->item(i);
            if (item->data(Qt::UserRole).toString() == id) {
                media_->setCurrentRow(i);
                break;
            }
        }
        statusBar()->showMessage(tr("Select Relink to locate %1.").arg(timeline_->clips()[row].label));
    }
    controls();
}

void Window::remove()
{
    if (!selected_)
        return;
    edit([&] {
        editor_.remove(*selected_);
        if (clipCount() == 0)
            selected_.reset();
        else
            selected_ = std::min(*selected_, clipCount() - 1);
    });
}

void Window::clipboard(bool cut)
{
    if (!selected_ || cancel_ || !editor_.copy(*selected_))
        return;
    if (cut)
        remove();
    else
        controls();
}

void Window::paste()
{
    if (!editor_.hasClipboard() || cancel_)
        return;
    size_t slot = selected_ ? *selected_ + 1 : clipCount();
    if (const auto row = segmentAt(positionUs_)) {
        const auto &segment = segments_[*row];
        slot = *row + (positionUs_ - segment.startUs >= segment.endUs - positionUs_ ? 1 : 0);
    }
    bool pasted = false;
    edit([&] { pasted = addClip(slot, [&](auto alternative) { return editor_.preparePaste(slot, alternative); }); });
    if (pasted)
        select(slot);
}

void Window::split()
{
    if (const auto row = segmentAt(positionUs_)) {
        const auto &segment = segments_[*row];
        if (positionUs_ == segment.startUs || positionUs_ == segment.endUs) {
            report(tr("The playhead is already at a clip boundary."));
            return;
        }
        edit([&] {
            editor_.split(*row, segment.sourceAt(seconds(positionUs_)));
            selected_ = *row + 1;
        });
        if (selected_)
            select(*selected_);
    }
}

void Window::move(size_t row, size_t slot)
{
    edit([&] { selected_ = editor_.move(row, slot); });
    if (selected_)
        select(*selected_);
}

void Window::trim(size_t row, bool in, double time)
{
    if (row >= segments_.size())
        return;
    edit([&] {
        const auto &segment = segments_[row];
        editor_.trim(row, in, segment.sourceAt(time));
        selected_ = row;
    });
}

void Window::history(bool redo)
{
    edit([&] { redo ? editor_.redo() : editor_.undo(); });
}

std::optional<size_t> Window::segmentAt(qint64 time) const
{
    if (segments_.empty())
        return {};
    const auto segment = std::partition_point(segments_.begin(), segments_.end(),
                                              [time](const auto &item) { return item.endUs <= time; });
    return segment == segments_.end() ? segments_.size() - 1 : static_cast<size_t>(segment - segments_.begin());
}

void Window::keyframe(bool forward)
{
    if (cancel_ || segments_.empty())
        return;
    if (forward) {
        for (const auto &segment : segments_) {
            const auto next = std::upper_bound(segment.safePoints.begin(), segment.safePoints.end(), positionUs_);
            if (next != segment.safePoints.end()) {
                seek(*next, false);
                return;
            }
        }
        seek(segments_.back().endUs, false);
    } else {
        for (auto segment = segments_.rbegin(); segment != segments_.rend(); ++segment) {
            const auto previous = std::lower_bound(segment->safePoints.begin(), segment->safePoints.end(), positionUs_);
            if (previous != segment->safePoints.begin()) {
                seek(*std::prev(previous), false);
                return;
            }
        }
        seek(0, false);
    }
}

void Window::seek(qint64 time, bool playing, bool verifySource)
{
    if (cancel_ || segments_.empty())
        return;
    positionUs_ = std::clamp(time, qint64{0}, segments_.back().endUs);
    timeline_->setPosition(seconds(positionUs_), playing);
    updateClock();
    const auto row = *segmentAt(positionUs_);
    const auto &segment = segments_[row];
    const auto &clip = editor_.project().clips[row];
    try {
        const auto &index = editor_.index(clip.source);
        const auto frame = index.frameAt(clip, segment.sourceAt(seconds(positionUs_)) + 0.0000005);
        if (current_ == row && frame >= 0) {
            preview_->seek(frame);
        } else {
            if (verifySource)
                index.checkSource();
            current_ = row;
            preview_->open(segment.path, frame, playing, segment.sourceEnd, segment.speed.multiplier());
        }
        setPlaying(playing);
    } catch (const std::exception &error) {
        if (handleMissingSource(row))
            return;
        current_.reset();
        preview_->stop();
        setPlaying(false);
        report(errorText(error));
    }
}

void Window::scrub(double time)
{
    if (!segments_.empty() && std::isfinite(time))
        seek(timelineTime(time, segments_.back().endUs), false);
}

void Window::togglePlayback()
{
    if (cancel_ || segments_.empty())
        return;
    if (playing_)
        setPlaying(false);
    else
        seek(positionUs_ >= segments_.back().endUs ? 0 : positionUs_, true);
}

void Window::setPlaying(bool playing)
{
    playing_ = playing;
    play_->setText(playing ? tr("Pause") : tr("Play"));
    preview_->setPlaying(playing);
}

void Window::advance()
{
    if (!playing_ || !current_)
        return;
    const auto next = *current_ + 1;
    if (next < segments_.size()) {
        // Playback errors recheck the path when libmpv cannot load the next clip.
        seek(segments_[next].startUs, true, /*verifySource=*/false);
    } else {
        positionUs_ = segments_.back().endUs;
        timeline_->setPosition(seconds(positionUs_), true);
        updateClock();
        setPlaying(false);
    }
}

void Window::clear()
{
    if (cancel_)
        return;
    editor_ = {};
    selected_.reset();
    positionUs_ = 0;
    refresh();
}

void Window::closeEvent(QCloseEvent *event)
{
    if (confirmDiscard()) {
        cancelJob();
        event->accept();
    } else {
        event->ignore();
    }
}

void Window::dragEnterEvent(QDragEnterEvent *event)
{
    if (!cancel_ && event->mimeData()->hasUrls())
        event->acceptProposedAction();
}

void Window::dropEvent(QDropEvent *event)
{
    QStringList paths;
    for (const auto &url : event->mimeData()->urls()) {
        if (url.isLocalFile())
            paths.append(url.toLocalFile());
    }
    if (!paths.isEmpty() && !cancel_) {
        importFiles(paths);
        event->acceptProposedAction();
    }
}
