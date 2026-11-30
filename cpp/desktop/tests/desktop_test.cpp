#include "appimage_launcher.h"
#include "preview.h"
#include "system_info.h"
#include "timeline.h"
#include "window.h"

#include <QAction>
#include <QClipboard>
#include <QDialog>
#include <QDialogButtonBox>
#include <QDir>
#include <QComboBox>
#include <QMessageBox>
#include <QTimer>
#include <QElapsedTimer>
#include <QFile>
#include <QFileInfo>
#include <QLabel>
#include <QOpenGLWidget>
#include <QListWidget>
#include <QPlatformSurfaceEvent>
#include <QMenuBar>
#include <QPlainTextEdit>
#include <QProcess>
#include <QPushButton>
#include <QSysInfo>
#include <QScrollBar>
#include <QSignalSpy>
#include <QStatusBar>
#include <QStandardPaths>
#include <QTemporaryDir>
#include <QWindow>
#include <QtTest>
#include <cstdio>

namespace {
constexpr auto missingMessage = "Relink or remove the missing media from the timeline.";
constexpr auto emptyMessage = "Open a video to preview it";

class SurfaceEvents final : public QObject {
public:
    int changes = 0;

protected:
    bool eventFilter(QObject *, QEvent *event) override
    {
        if (event->type() == QEvent::PlatformSurface)
            ++changes;
        return false;
    }
};

QString makeMedia(const QTemporaryDir &directory, const QString &name, const QString &color, bool hevc = false,
                  const QString &audioCodec = QStringLiteral("aac"))
{
    const QString path = directory.filePath(name);
    QProcess process;
    const QString ffmpeg = QStandardPaths::findExecutable("ffmpeg");
    const QString encoder = hevc ? "libx265" : "libx264";
    QStringList args{"-nostdin", "-v", "error", "-f", "lavfi", "-i",
                     QString("color=%1:size=320x180:rate=25:duration=4").arg(color),
                     "-f", "lavfi", "-i", "sine=frequency=440:sample_rate=48000:duration=4",
                     "-c:v", encoder, "-threads", "2", "-g", "25",
                     "-pix_fmt", hevc ? "yuv420p10le" : "yuv420p"};
    if (hevc)
        args << "-tag:v" << "hvc1" << "-x265-params" << "pools=1:frame-threads=1:log-level=error:open-gop=0";
    if (audioCodec.isEmpty())
        args << "-an" << "-level:v" << "4.2";
    else
        args << "-c:a" << audioCodec;
    args << QDir::toNativeSeparators(path);
    process.start(ffmpeg, args);
    if (!process.waitForFinished(20000) || process.exitStatus() != QProcess::NormalExit
        || process.exitCode() != 0) {
        qWarning().noquote() << process.errorString() << process.readAllStandardError();
        return QString{};
    }
    return path;
}
}

class DesktopTest final : public QObject {
    Q_OBJECT

private slots:
    void systemInformationFormat()
    {
        SystemInformation info;
        info.version = SPOOLCUT_VERSION;
        info.distribution = "Debian GNU/Linux 13 (trixie)";
        info.cpu = "AMD Ryzen 7 7700X 8-Core Processor";
        info.gpus = {"NVIDIA GeForce RTX 4070 Ti", "NVIDIA GeForce RTX 4070 Ti",
                     "Navi 32 [Radeon RX 7700 XT / 7800 XT]", "/home/alice/private.mp4",
                     "alice@example.test", "192.168.1.8", "fe80::1",
                     "01:23:45:67:89:ab", "550e8400-e29b-41d4-a716-446655440000"};
        info.drivers = {"NVIDIA 32.0.15.7223", "C:\\Users\\Alice\\driver.dll"};
        info.glVersion = "4.5 (Core Profile) Mesa 24.3.4";
        info.mpv = "0.40.0\nUSERNAME=alice";
        const auto report = info.report();
        QVERIFY(report.startsWith("### Application\n- SpoolCut version: " SPOOLCUT_VERSION));
        QVERIFY(report.contains("- Linux distribution: Debian GNU/Linux 13 (trixie)\n"));
        QVERIFY(report.contains("- CPU model: AMD Ryzen 7 7700X 8-Core Processor\n"));
        QCOMPARE(report.count("NVIDIA GeForce RTX 4070 Ti"), 1);
        QVERIFY(report.contains("Radeon RX 7700 XT / 7800 XT"));
        QVERIFY(report.contains("- Graphics driver: NVIDIA 32.0.15.7223"));
        QVERIFY(report.contains("- OpenGL version: 4.5 (Core Profile) Mesa 24.3.4\n"));
        QVERIFY(report.contains("- libmpv version: Unknown or unavailable"));
        QVERIFY(report.contains("- RAM (OS-reported): Unknown or unavailable"));
        for (const auto *personal : {"alice", "Alice", "192.168", "fe80", "01:23", "550e8400", "private.mp4"})
            QVERIFY2(!report.contains(QLatin1String(personal)), personal);
        QCOMPARE(mediaToolVersion("ffmpeg version 7.1.5-0+deb13u1 Copyright (c)\n", "ffmpeg"),
                 QString("7.1.5-0+deb13u1"));
        QCOMPARE(mediaToolVersion("ffprobe version N-117037-g12345\r\n", "ffprobe"),
                 QString("N-117037-g12345"));
        QVERIFY(mediaToolVersion("ffprobe version /home/alice/bin/ffprobe", "ffprobe").isEmpty());
        QVERIFY(mediaToolVersion("ffprobe version 7.1.5", "ffmpeg").isEmpty());
        QVERIFY(mediaToolVersion("ffprobe version ", "ffprobe").isEmpty());
    }

    void systemInformationDialog()
    {
        QCoreApplication::setApplicationVersion(SPOOLCUT_VERSION);
        QProcess cli;
        cli.start(QStringLiteral(SPOOLCUT_CLI), {"--version"});
        QVERIFY(cli.waitForFinished());
        QCOMPARE(cli.readAllStandardOutput().trimmed(), QByteArray("SpoolCut " SPOOLCUT_VERSION));

        Window window;
        window.show();
        QAction *information = nullptr;
        for (auto *action : window.menuBar()->findChildren<QAction *>()) {
            if (action->text() == "&System Information")
                information = action;
        }
        QVERIFY(information);
        QVERIFY(QTest::qWaitForWindowExposed(&window));
        const bool wayland = QGuiApplication::platformName().startsWith("wayland");
        // Wayland needs keyboard focus to claim the selection. Headless
        // Weston has no seat and Qt can treat exposure as activation there.
        const bool checkClipboard = !wayland || QTest::qWaitFor([&] {
            return QGuiApplication::focusWindow() == window.windowHandle();
        }, 3000);
        auto *clipboard = QGuiApplication::clipboard();
        const QString sentinel("clipboard sentinel");
        if (checkClipboard)
            clipboard->setText(sentinel);
        const auto beforeCopy = clipboard->text();
        if (checkClipboard)
            QCOMPARE(beforeCopy, sentinel);
        if (checkClipboard && wayland)
            QVERIFY(clipboard->ownsClipboard());
        information->trigger();
        auto *dialog = window.findChild<QDialog *>();
        QVERIFY(dialog);
        auto *report = dialog->findChild<QPlainTextEdit *>();
        auto *buttons = dialog->findChild<QDialogButtonBox *>();
        QVERIFY(report && buttons);
        QPushButton *copy = nullptr;
        for (auto *button : buttons->findChildren<QPushButton *>()) {
            if (button->text() == "Copy Information")
                copy = button;
        }
        QVERIFY(copy);
        QVERIFY(report->isReadOnly());
        QVERIFY(!copy->isEnabled());
        QTRY_VERIFY_WITH_TIMEOUT(copy->isEnabled(), 8000);
        const auto text = report->toPlainText();
        QVERIFY(text.contains("- SpoolCut version: " SPOOLCUT_VERSION "\n"));
        if (!QStringLiteral(SPOOLCUT_BUILD_REVISION).isEmpty())
            QVERIFY(text.contains("- Build revision: " SPOOLCUT_BUILD_REVISION "\n"));
        QVERIFY(text.contains("- Build architecture: " + QSysInfo::buildCpuArchitecture()));
        QVERIFY(text.contains("- Qt version: " + QString::fromLatin1(qVersion())));
#ifdef Q_OS_WIN
        QVERIFY(text.contains("- OS and version: Windows"));
#elif defined(Q_OS_LINUX)
        QVERIFY(text.contains("- OS and version: Linux "));
#endif
        for (const auto *tool : {"libmpv", "FFmpeg", "FFprobe"}) {
            const auto label = QString("- %1 version: ").arg(QLatin1String(tool));
            QVERIFY(text.contains(label));
            QVERIFY2(!text.contains(label + "Unknown"), qPrintable(text));
        }
        QCOMPARE(clipboard->text(), beforeCopy);
        copy->click();
        if (checkClipboard)
            QTRY_COMPARE(clipboard->text(), text);
        dialog->reject();
    }

    void proportionalTimeline() {
        Timeline timeline;
        timeline.resize(824, 180);
        timeline.setClips({{"A", 2, {}}, {"B", 6, {}}});
        QCOMPARE(timeline.xAt(2) - timeline.xAt(0), 100 * 2);
        QCOMPARE(timeline.xAt(8) - timeline.xAt(2), 100 * 6);
        timeline.setPosition(2);
        timeline.zoom(2);
        QCOMPARE(timeline.xAt(2), 212);
        QCOMPARE(timeline.xAt(2) - timeline.xAt(1), 200);
        timeline.fit();
        timeline.zoom(0.5);
        QCOMPARE(timeline.xAt(8) - timeline.xAt(0), 400);
        QVERIFY(timeline.xAt(8) < timeline.width() * 0.60);
        timeline.fit();
        QCOMPARE(timeline.xAt(8), 812);
        QSignalSpy scrub(&timeline, &Timeline::scrubbed);
        QTest::mouseClick(&timeline, Qt::LeftButton, Qt::NoModifier, QPoint(412, 24));
        QCOMPARE(scrub.size(), 1);
        QCOMPARE(scrub.takeFirst().at(0).toDouble(), 4);

        timeline.setClips({{"A", 2, {0, 1}}, {"B", 6, {0, 2, 4}}});
        QTest::mouseClick(&timeline, Qt::LeftButton, Qt::NoModifier, QPoint(131, 24));
        QCOMPARE(scrub.takeFirst()[0].toDouble(), 1);
        QSignalSpy moved(&timeline, &Timeline::moved);
        QTest::mousePress(&timeline, Qt::LeftButton, Qt::NoModifier, QPoint(100, 66));
        QTest::mouseRelease(&timeline, Qt::LeftButton, Qt::NoModifier, QPoint(810, 66));
        QCOMPARE(moved.size(), 1);
        QCOMPARE(moved[0][0].toULongLong(), quint64{0});
        QCOMPARE(moved[0][1].toULongLong(), quint64{2});
        QSignalSpy trimmed(&timeline, &Timeline::trimmed);
        QTest::mousePress(&timeline, Qt::LeftButton, Qt::NoModifier, QPoint(210, 66));
        QTest::mouseRelease(&timeline, Qt::LeftButton, Qt::NoModifier, QPoint(112, 66));
        QCOMPARE(trimmed.size(), 1);
        QVERIFY(!trimmed[0][1].toBool());
        QCOMPARE(trimmed[0][2].toDouble(), 1);
    }

    void mediaBinAndStatus()
    {
        Window window;
        window.show();
        auto *bin = window.findChild<QListWidget *>();
        QVERIFY(bin);
        bin->addItem("Short");
        QTRY_COMPARE(bin->horizontalScrollBar()->maximum(), 0);
        bin->addItem(QString(150, u'W') + QStringLiteral("\n1920 × 1080 · HEVC / AAC-LC · 25 fps"));
        QTRY_VERIFY(bin->horizontalScrollBar()->maximum() > 0);
        delete bin->takeItem(1);
        QTRY_COMPARE(bin->horizontalScrollBar()->maximum(), 0);

        auto *status = window.statusBar();
        const auto actions = status->actions();
        QCOMPARE(actions.size(), 1);
        auto *copy = actions.front();
        status->clearMessage();
        QVERIFY(!copy->isEnabled());
        const auto message = QStringLiteral("First line\nSecond line");
        status->showMessage(message);
        QVERIFY(copy->isEnabled());
        auto *clipboard = QApplication::clipboard();
        clipboard->setText(QStringLiteral("Previous clipboard contents"));
        if (clipboard->text() == QStringLiteral("Previous clipboard contents")) {
            copy->trigger();
            QCOMPARE(clipboard->text(), message);
        }
    }

    void editingKeepsPreviewResponsive()
    {
        QTemporaryDir directory;
        QVERIFY(directory.isValid());
        const auto first = makeMedia(directory, "wide.mp4", "red");
        const auto second = makeMedia(directory, "close.mp4", "blue");
        QVERIFY(!first.isEmpty() && !second.isEmpty());
        Window window;
        QSignalSpy frames(window.preview(), &Preview::frameDrawn);
        QSignalSpy failures(&window, &Window::problem);
        window.show();
        window.importFiles({first, second}, true);
        QTRY_COMPARE_WITH_TIMEOUT(window.clipCount(), size_t{2}, 10000);
        QTRY_VERIFY_WITH_TIMEOUT(!frames.isEmpty(), 5000);

        auto *timeline = window.timeline();
        timeline->fit();
        const auto pixelsPerSecond = timeline->xAt(1) - timeline->xAt(0);
        QTest::mousePress(timeline, Qt::LeftButton, Qt::NoModifier, QPoint(timeline->xAt(0.02), 66));
        QTest::mouseRelease(timeline, Qt::LeftButton, Qt::NoModifier, QPoint(timeline->xAt(1.0), 66));
        QCOMPARE(timeline->duration(), 7.0);
        QCOMPARE(timeline->xAt(1) - timeline->xAt(0), pixelsPerSecond);
        window.scrub(2.0);
        QAction *split = nullptr;
        for (auto *action : window.menuBar()->findChildren<QAction *>()) {
            if (action->text() == "&Split at playhead")
                split = action;
        }
        QVERIFY(split && split->isEnabled());
        split->trigger();
        QCOMPARE(window.clipCount(), size_t{3});
        frames.clear();
        window.scrub(3.3);
        window.togglePlayback();
        QTRY_VERIFY_WITH_TIMEOUT(!frames.isEmpty(), 5000);
        QTRY_VERIFY_WITH_TIMEOUT(window.preview()->position() > 0.8, 5000);
        QCOMPARE(failures.size(), 0);
    }

    void projectEditingAndExport()
    {
        using spoolcut::Project;
        QTemporaryDir directory(QDir::tempPath() + "/SpoolCut ü project-XXXXXX");
        QVERIFY(directory.isValid());
        const auto a = makeMedia(directory, "a kırmızı.mp4", "red");
        const auto b = makeMedia(directory, "b mavi.mp4", "blue");
        QVERIFY(!a.isEmpty() && !b.isEmpty());

        spoolcut::Cancel cancel{false};
        spoolcut::Editor editor;
        editor.import({a, b});
        editor.setIndex(a, spoolcut::IndexedSource::open(a, cancel));
        editor.setIndex(b, spoolcut::IndexedSource::open(b, cancel));
        QCOMPARE(editor.insertSource("source-1", 0), size_t{0});
        QCOMPARE(editor.insertSource("source-2", 1), size_t{1});
        editor.trim(0, true, 1.04);
        editor.split(0, 2.06);
        QCOMPARE(editor.project().clips.size(), size_t{3});
        QCOMPARE(editor.project().clips[0].outPts, editor.project().clips[1].inPts);
        const auto edited = editor.project();
        QCOMPARE(editor.move(2, 0), size_t{0});
        QCOMPARE(editor.project().clips.front().source, QString("source-2"));
        editor.undo();
        QVERIFY(editor.project() == edited);
        editor.redo();
        QVERIFY(editor.copy(0));
        editor.remove(0);
        editor.paste(editor.project().clips.size());
        QCOMPARE(editor.project().clips.back().source, QString("source-2"));
        const auto path = directory.filePath("kurgu ü.spoolcut.json");
        editor.save(path);
        QVERIFY(!editor.dirty());
        const auto portable = Project::load(path);
        QCOMPARE(portable.sources.at("source-1"), QFileInfo(a).fileName());
        const auto plan = spoolcut::plan(portable, directory.path(), cancel);

        Window window;
        QSignalSpy failures(&window, &Window::problem);
        QSignalSpy idle(&window, &Window::idle);
        QSignalSpy exports(&window, &Window::exported);
        QSignalSpy frames(window.preview(), &Preview::frameDrawn);
        window.show();
        QVERIFY(window.openProject(path));
        QTRY_COMPARE_WITH_TIMEOUT(idle.size(), 1, 15000);
        QCOMPARE(window.sourceCount(), size_t{2});
        QCOMPARE(window.clipCount(), size_t{3});
        QVERIFY(qAbs(window.timeline()->duration() - static_cast<double>(plan.durationUs) / 1e6) < 0.000001);
        QTRY_VERIFY_WITH_TIMEOUT(!frames.isEmpty(), 10000);
        QTRY_VERIFY_WITH_TIMEOUT(qAbs(window.preview()->position() - 1.0) < 0.06, 5000);
        const auto output = directory.filePath("kayıt ü.mkv");
        window.startExport(output);
        QTRY_COMPARE_WITH_TIMEOUT(exports.size(), 1, 25000);
        QVERIFY(QFileInfo(output).size() > 0);
        QCOMPARE(failures.size(), 0);

        window.startExport(output);
        QTRY_COMPARE_WITH_TIMEOUT(failures.size(), 1, 10000);
        QVERIFY(failures.takeFirst()[0].toString().contains("output already exists"));
        QVERIFY(QFileInfo(output).size() > 0);

        // Repeated clips keep the worker active while the event loop delivers cancellation.
        auto repeated = portable;
        repeated.clips.assign(35, portable.clips.front());
        const auto repeatedPath = directory.filePath("cancel.spoolcut.json");
        repeated.save(repeatedPath);
        QVERIFY(window.openProject(repeatedPath));
        QTRY_COMPARE_WITH_TIMEOUT(idle.size(), 4, 15000);
        const auto cancelledOutput = directory.filePath("cancel.mkv");
        window.startExport(cancelledOutput);
        const auto staging = QDir(directory.path());
        QTRY_VERIFY_WITH_TIMEOUT(!staging.entryList({".spoolcut-*"}, QDir::Dirs | QDir::Hidden).isEmpty(), 10000);
        window.cancelJob();
        QTRY_COMPARE_WITH_TIMEOUT(idle.size(), 5, 15000);
        QVERIFY(!QFileInfo::exists(cancelledOutput));
        QVERIFY(staging.entryList({".spoolcut-*"}, QDir::Dirs | QDir::Hidden).isEmpty());
        QCOMPARE(failures.size(), 1);
        QVERIFY(failures.takeFirst()[0].toString().contains("cancelled"));

        const auto movedPath = directory.filePath("moved ü clip.mp4");
        QVERIFY(QFile::rename(b, movedPath));
        QVERIFY(window.openProject(path));
        QTRY_COMPARE_WITH_TIMEOUT(idle.size(), 6, 15000);
        QCOMPARE(window.clipCount(), size_t{3});
        QCOMPARE(window.sourceCount(), size_t{2});
        QCOMPARE(failures.size(), 1);
        auto *bin = window.findChild<QListWidget *>();
        QVERIFY(bin);
        auto *missingRow = bin->item(1);
        QVERIFY(missingRow->text().contains("Missing file"));
        auto *timeline = window.timeline();
        QCOMPARE(timeline->clips().size(), size_t{3});
        QVERIFY(!timeline->hasTiming());
        QVERIFY(timeline->clips()[0].unavailable.isEmpty());
        QVERIFY(timeline->clips()[1].unavailable.isEmpty());
        QCOMPARE(timeline->clips()[2].unavailable, QString("Missing media"));
        auto *placeholder = window.preview()->findChild<QLabel *>();
        QVERIFY(placeholder && placeholder->isVisible());
        QCOMPARE(placeholder->text(), QString(missingMessage));
        QCOMPARE(placeholder->palette().color(QPalette::Window), UnavailableMediaStyle::fill);
        QVERIFY(timeline->clips()[0].color != timeline->clips()[2].color);

        const auto missingX = timeline->xAt(timeline->duration() - timeline->clips().back().duration / 2);
        QTest::mouseClick(timeline, Qt::LeftButton, Qt::NoModifier, QPoint(qRound(missingX), 66));
        QCOMPARE(bin->currentItem(), missingRow);
        window.relinkSource("source-2", movedPath);
        QTRY_COMPARE_WITH_TIMEOUT(idle.size(), 7, 15000);
        QCOMPARE(bin->currentItem(), missingRow);
        QVERIFY(timeline->hasTiming());
        QCOMPARE(timeline->clips().size(), size_t{3});
        QVERIFY(timeline->clips().back().unavailable.isEmpty());
        QVERIFY(window.saveProject(path));
        const auto relinked = Project::load(path);
        QVERIFY(relinked.clips == portable.clips);
        QCOMPARE(relinked.sources.at("source-2"), QFileInfo(movedPath).fileName());
        window.close();
    }

    void relinkFirstPreview()
    {
        QTemporaryDir directory;
        QVERIFY(directory.isValid());
        const auto original = makeMedia(directory, "original.mp4", "red");
        QVERIFY(!original.isEmpty());
        spoolcut::Cancel cancel{false};
        spoolcut::Editor editor;
        editor.import({original});
        editor.setIndex(original, spoolcut::IndexedSource::open(original, cancel));
        editor.insertSource("source-1", 0);
        const auto project = directory.filePath("test.spoolcut.json");
        editor.save(project);
        const auto moved = directory.filePath("moved.mp4");
        QVERIFY(QFile::rename(original, moved));

        Window window;
        window.show();
        QVERIFY(QTest::qWaitForWindowExposed(&window));
        QPointer<QWindow> nativeWindow = window.windowHandle();
        QVERIFY(nativeWindow);
        SurfaceEvents surfaceEvents;
        nativeWindow->installEventFilter(&surfaceEvents);
        QSignalSpy idle(&window, &Window::idle);
        QSignalSpy frames(window.preview(), &Preview::frameDrawn);
        QVERIFY(window.openProject(project));
        QTRY_COMPARE_WITH_TIMEOUT(idle.size(), 1, 15000);
        auto *placeholder = window.preview()->findChild<QLabel *>();
        QVERIFY(placeholder && placeholder->isVisible());
        QCOMPARE(placeholder->text(), QString(missingMessage));
        QVERIFY(window.preview()->renderer().isEmpty());

        window.relinkSource("source-1", moved);
        QTRY_COMPARE_WITH_TIMEOUT(idle.size(), 2, 15000);
        QTRY_VERIFY_WITH_TIMEOUT(!frames.isEmpty(), 10000);
        QVERIFY(!placeholder->isVisible());
        QVERIFY(window.timeline()->hasTiming());
        QVERIFY(window.isWindowModified());
        QVERIFY(nativeWindow && window.windowHandle() == nativeWindow);
        QCOMPARE(surfaceEvents.changes, 0);

        const auto actions = window.findChildren<QAction *>();
        const auto undo = std::find_if(actions.begin(), actions.end(), [](const auto *action) {
            return action->text() == "Undo";
        });
        const auto redo = std::find_if(actions.begin(), actions.end(), [](const auto *action) {
            return action->text() == "Redo";
        });
        QVERIFY(undo != actions.end() && redo != actions.end());
        QVERIFY((*undo)->isEnabled());
        (*undo)->trigger();
        QCOMPARE(placeholder->text(), QString(missingMessage));
        QVERIFY(!window.isWindowModified());
        QVERIFY((*redo)->isEnabled());
        (*redo)->trigger();
        QVERIFY(window.timeline()->hasTiming());
        QVERIFY(window.isWindowModified());
        window.clear();
        QVERIFY(placeholder->isVisible());
        QCOMPARE(placeholder->text(), QString(emptyMessage));
        QVERIFY(placeholder->palette().color(QPalette::Window) != UnavailableMediaStyle::fill);
    }

    void sourceMovedDuringPlayback()
    {
        QTemporaryDir directory;
        QVERIFY(directory.isValid());
        const auto a = makeMedia(directory, "first.mp4", "red");
        const auto b = makeMedia(directory, "second.mp4", "blue");
        QVERIFY(!a.isEmpty() && !b.isEmpty());

        Window window;
        QSignalSpy idle(&window, &Window::idle);
        QSignalSpy problems(&window, &Window::problem);
        QSignalSpy frames(window.preview(), &Preview::frameDrawn);
        QSignalSpy previewErrors(window.preview(), &Preview::failed);
        window.show();
        window.importFiles({a, b}, true);
        QTRY_COMPARE_WITH_TIMEOUT(idle.size(), 1, 15000);
        QTRY_VERIFY_WITH_TIMEOUT(!frames.isEmpty(), 10000);
        const auto projectPath = directory.filePath("untitled.spoolcut.json");
        QVERIFY(window.saveProject(projectPath));
        const auto before = spoolcut::Project::load(projectPath);

        const auto moved = directory.filePath("moved second.mp4");
        window.scrub(3.0);
        window.togglePlayback();
        QVERIFY(QFile::rename(b, moved));
        auto *timeline = window.timeline();
        QVERIFY(timeline->hasTiming());
        QTRY_VERIFY_WITH_TIMEOUT(!timeline->hasTiming(), 8000);
        QCOMPARE(previewErrors.size(), 1);
        QCOMPARE(timeline->clips().size(), size_t{2});
        QVERIFY(timeline->clips()[0].unavailable.isEmpty());
        QCOMPARE(timeline->clips()[1].unavailable, QString("Missing media"));
        QCOMPARE(problems.size(), 1);
        QVERIFY(problems.first()[0].toString().contains("second.mp4"));
        auto *bin = window.findChild<QListWidget *>();
        QVERIFY(bin);
        QCOMPARE(bin->currentItem(), bin->item(1));
        QVERIFY(bin->currentItem()->text().contains("Missing file"));
        auto *placeholder = window.preview()->findChild<QLabel *>();
        QVERIFY(placeholder && placeholder->isVisible());
        QCOMPARE(placeholder->text(), QString(missingMessage));
        QCOMPARE(placeholder->palette().color(QPalette::Window), UnavailableMediaStyle::fill);
        QVERIFY(!window.isWindowModified());
        QVERIFY(window.saveProject(projectPath));
        QVERIFY(spoolcut::Project::load(projectPath) == before);

        frames.clear();
        window.relinkSource("source-2", moved);
        QTRY_COMPARE_WITH_TIMEOUT(idle.size(), 2, 15000);
        QVERIFY(timeline->hasTiming());
        QVERIFY(timeline->clips()[1].unavailable.isEmpty());
        QTRY_VERIFY_WITH_TIMEOUT(!frames.isEmpty(), 10000);
        QVERIFY(!placeholder->isVisible());
        QVERIFY(window.saveProject(projectPath));

#ifdef Q_OS_LINUX
        // An open file can survive a rename on Linux. A preview error is
        // the trigger for rechecking its path, including on the same clip.
        frames.clear();
        window.scrub(0);
        QTRY_VERIFY_WITH_TIMEOUT(!frames.isEmpty(), 10000);
        const auto movedFirst = directory.filePath("moved first.mp4");
        QVERIFY(QFile::rename(a, movedFirst));
        window.togglePlayback();
        QVERIFY(timeline->hasTiming());
        emit window.preview()->failed("Media load failed");
        QVERIFY(!timeline->hasTiming());
        QCOMPARE(timeline->clips()[0].unavailable, QString("Missing media"));
        QVERIFY(timeline->clips()[1].unavailable.isEmpty());
        QVERIFY(placeholder->isVisible());
        QCOMPARE(placeholder->text(), QString(missingMessage));
#endif
        window.close();
    }

#ifdef Q_OS_LINUX
    void launcherInstallation() {
        QTemporaryDir directory;
        QVERIFY(directory.isValid());
        const QString data = directory.filePath("data");
        const QString launcher = QDir(data).filePath(QString("applications/%1.desktop")
                                                     .arg(QLatin1String(spoolCutDesktopId)));
        const QStringList names{"SpoolCut test.AppImage",
                                QStringLiteral(R"(SpoolCut = "ü" %F $tag \.AppImage)")};
        const QString media = directory.filePath("example clip.mp4");
        const QString gio = QStandardPaths::findExecutable("gio");
        QVERIFY(!gio.isEmpty());
        for (const auto &name : names) {
            const QString image = directory.filePath(name);
            QFile stub(image);
            QVERIFY(stub.open(QIODevice::WriteOnly));
            const QByteArray script = "#!/bin/sh\nprintf '%s' \"$1\" > \"$0.args\"\n";
            QCOMPARE(stub.write(script), script.size());
            stub.close();
            QVERIFY(stub.setPermissions(QFile::ReadOwner | QFile::WriteOwner | QFile::ExeOwner));
            QVERIFY2(installAppImageLauncher(image, data).isEmpty(), qPrintable(image));
            QProcess launch;
            launch.start(gio, {"launch", launcher, media});
            QVERIFY(launch.waitForFinished());
            QCOMPARE(launch.exitCode(), 0);
            QFile arguments(image + ".args");
            QTRY_VERIFY_WITH_TIMEOUT(arguments.exists(), 4000);
            QVERIFY(arguments.open(QIODevice::ReadOnly));
            QCOMPARE(arguments.readAll(), media.toUtf8());
        }
        QFile outsider(launcher);
        QVERIFY(outsider.open(QIODevice::WriteOnly | QIODevice::Truncate));
        QCOMPARE(outsider.write("custom launcher"), 15);
        outsider.close();
        QVERIFY(installAppImageLauncher(directory.filePath(names.front()), data).isEmpty());
        QVERIFY(outsider.open(QIODevice::ReadOnly));
        QCOMPARE(outsider.readAll(), QByteArray("custom launcher"));
    }
#endif

    void incompatibleAudioStaysInMediaBin()
    {
        QTemporaryDir directory(QDir::tempPath() + "/SpoolCut ü audio-XXXXXX");
        QVERIFY(directory.isValid());
        const auto aac = makeMedia(directory, "01 AAC.mp4", "red");
        const auto pcm = makeMedia(directory, "02 PCM.mov", "blue", false, QStringLiteral("pcm_s24le"));
        QVERIFY(!aac.isEmpty() && !pcm.isEmpty());

        Window window;
        QSignalSpy failures(&window, &Window::problem);
        QSignalSpy idle(&window, &Window::idle);
        window.show();
        window.importFiles({aac}, true);
        QTRY_COMPARE_WITH_TIMEOUT(idle.size(), 1, 15000);
        QCOMPARE(window.clipCount(), size_t{1});
        window.importFiles({pcm}, true);
        QTRY_COMPARE_WITH_TIMEOUT(idle.size(), 2, 15000);
        QCOMPARE(window.sourceCount(), size_t{2});
        QCOMPARE(window.clipCount(), size_t{1});
        QCOMPARE(failures.size(), 1);
        QVERIFY(failures.front().front().toString().contains("AAC-LC and PCM 24-bit"));
        const auto *bin = window.findChild<QListWidget *>();
        QVERIFY(bin && bin->count() == 2);
        QVERIFY(bin->item(0)->text().contains("H264 / AAC-LC"));
        QVERIFY(bin->item(1)->text().contains("H264 / PCM 24-bit"));
    }

    void retimedEditingAndPreview()
    {
        using spoolcut::TimeBase;
        const TimeBase sourceFps{25, 1};
        const TimeBase timelineFps{30, 1};
        QTemporaryDir directory(QDir::tempPath() + "/SpoolCut ü speed-XXXXXX");
        QVERIFY(directory.isValid());
        const auto path = makeMedia(directory, "retiming.mp4", "red", false, {});
        QVERIFY(!path.isEmpty());

        spoolcut::Cancel cancel{false};
        spoolcut::Editor editor;
        editor.import({path});
        editor.setIndex(path, spoolcut::IndexedSource::open(path, cancel));
        QVERIFY(!editor.project().timelineFps);
        editor.apply(editor.prepareFps(sourceFps));
        QVERIFY(editor.project().manualFps && editor.project().timelineFps == sourceFps);
        editor.apply(editor.prepareFps({}));
        editor.insertSource("source-1", 0);
        QVERIFY(!editor.project().manualFps && editor.project().timelineFps == sourceFps);
        editor.remove(0);
        QVERIFY(!editor.project().timelineFps);
        editor.insertSource("source-1", 0);
        editor.insertSource("source-1", 1);
        editor.trim(0, false, 1.0);
        const auto native = editor.project();
        QVERIFY_EXCEPTION_THROWN(editor.prepareFps(TimeBase{120, 1}), spoolcut::Error);
        QVERIFY(editor.project() == native);
        editor.apply(editor.prepareFps(timelineFps));
        const auto edited = editor.project();
        QCOMPARE(edited.clips, native.clips);
        QCOMPARE(editor.segments()[0].endUs, 833333);
        QCOMPARE(editor.segments()[1].safePoints.at(1), 1666667);

        editor.undo();
        QVERIFY(editor.project() == native);
        editor.redo();
        QVERIFY(editor.project() == edited);
        editor.split(1, 1.0);
        QCOMPARE(editor.project().clips.size(), size_t{3});
        QVERIFY(editor.copy(0));
        editor.paste(editor.project().clips.size());
        QCOMPARE(editor.segments().back().speed.fraction(), QString("6/5"));
        editor.undo();
        editor.undo();
        QVERIFY(editor.project() == edited);
        editor.remove(1);
        editor.remove(0);
        QVERIFY(editor.project().timelineFps == timelineFps);
        editor.undo();
        editor.undo();

        const auto projectPath = directory.filePath("speed.spoolcut.json");
        editor.save(projectPath);
        const auto restored = spoolcut::Project::load(projectPath);
        QCOMPARE(restored.clips, edited.clips);
        QVERIFY(restored.timelineFps == timelineFps && restored.manualFps);
        Window window;
        QSignalSpy failures(&window, &Window::problem);
        QSignalSpy idle(&window, &Window::idle);
        QSignalSpy frames(window.preview(), &Preview::frameDrawn);
        window.show();
        QVERIFY(window.openProject(projectPath));
        QTRY_COMPARE_WITH_TIMEOUT(idle.size(), 1, 15000);
        QTRY_VERIFY_WITH_TIMEOUT(!frames.isEmpty(), 10000);
        const auto *fps = window.findChild<QComboBox *>("timelineFps");
        QVERIFY(fps && fps->currentText() == "30 fps");
        QCOMPARE(window.timeline()->duration(), 4.166667);
        QVERIFY(window.timeline()->clips().front().retiming.contains("1.2×"));

        window.scrub(1.25);
        QTRY_VERIFY_WITH_TIMEOUT(qAbs(window.preview()->position() - 0.5) < 0.06, 5000);
        window.scrub(5.0 / 12.0);
        QTRY_VERIFY_WITH_TIMEOUT(qAbs(window.preview()->position() - 0.5) < 0.06, 5000);
        QSignalSpy joined(window.preview(), &Preview::ended);
        window.togglePlayback();
        QTRY_COMPARE_WITH_TIMEOUT(joined.size(), 1, 3000);
        QTRY_VERIFY_WITH_TIMEOUT(window.preview()->position() > 0.12 && window.preview()->position() < 0.6, 4000);
        window.togglePlayback();
        QCOMPARE(failures.size(), 0);

        const auto moved = directory.filePath("moved speed.mp4");
        QVERIFY(QFile::rename(path, moved));
        QVERIFY(window.openProject(projectPath));
        QTRY_COMPARE_WITH_TIMEOUT(idle.size(), 2, 15000);
        QVERIFY(!window.timeline()->hasTiming());
        window.relinkSource("source-1", moved);
        QTRY_COMPARE_WITH_TIMEOUT(idle.size(), 3, 15000);
        QCOMPARE(window.timeline()->duration(), 4.166667);
        QVERIFY(window.saveProject(projectPath));
        window.close();
    }

    void cameraRetimedPreview()
    {
        const auto path = qEnvironmentVariable("SPOOLCUT_HEVC_REGRESSION");
        if (path.isEmpty())
            QSKIP("Set SPOOLCUT_HEVC_REGRESSION to the supplied HEVC recording");
        QTemporaryDir directory;
        QVERIFY(directory.isValid());
        spoolcut::Cancel cancel{false};
        spoolcut::Editor editor;
        const auto source = spoolcut::IndexedSource::open(path, cancel);
        const auto &info = source.info();
        QCOMPARE(info.timing, spoolcut::FrameTiming::Irregular);
        QVERIFY(info.safeInPts.size() > 3);
        editor.import({path});
        editor.setIndex(path, source);
        editor.apply(editor.prepareFps(spoolcut::TimeBase{30, 1}));
        editor.insertSource("source-1", 0);
        editor.trim(0, false, info.videoBase.seconds(info.safeInPts[1]));
        const auto native = directory.filePath("native-30.mp4");
        spoolcut::exportProject(editor.project(), directory.path(), native, cancel);
        editor.remove(0);
        editor.insertSource("source-1", 0);
        editor.trim(0, true, info.videoBase.seconds(info.safeInPts[info.safeInPts.size() - 2]));
        editor.import({native});
        editor.setIndex(native, spoolcut::IndexedSource::open(native, cancel));
        editor.insertSource("source-2", 1);
        const auto segments = editor.segments();
        QCOMPARE(segments[0].speed.fraction(), QString("6/5"));
        QCOMPARE(segments[1].speed.fraction(), QString("1/1"));
        QCOMPARE(segments[0].sourceEnd, 46.785);
        const auto saved = directory.filePath("camera.json");
        editor.save(saved);

        Window window;
        QSignalSpy idle(&window, &Window::idle);
        QSignalSpy failures(&window, &Window::problem);
        QSignalSpy frames(window.preview(), &Preview::frameDrawn);
        QSignalSpy ended(window.preview(), &Preview::ended);
        window.show();
        QVERIFY(window.openProject(saved));
        QTRY_COMPARE_WITH_TIMEOUT(idle.size(), 1, 15000);
        QTRY_VERIFY_WITH_TIMEOUT(!frames.isEmpty(), 10000);
        QVERIFY(window.timeline()->clips().front().retiming.contains("Variable timing"));
        window.scrub(static_cast<double>(segments[0].endUs) / 1e6 - 0.25);
        QTRY_VERIFY_WITH_TIMEOUT(window.preview()->position() > 46.4, 10000);
        window.togglePlayback();
        QTRY_VERIFY_WITH_TIMEOUT(!ended.isEmpty(), 10000);
        QTRY_VERIFY_WITH_TIMEOUT(window.preview()->position() < segments[1].sourceEnd, 3000);
        window.close();
        QCOMPARE(failures.size(), 0);
    }

    void alternativeTimelineFps()
    {
        QTemporaryDir directory;
        QVERIFY(directory.isValid());
        const auto path = makeMedia(directory, "cfr.mp4", "red", false, {});
        QVERIFY(!path.isEmpty());
        const auto slower = directory.filePath("half-rate.mp4");
        QProcess remux;
        remux.start(QStandardPaths::findExecutable("ffmpeg"),
                    {"-v", "error", "-i", path, "-c", "copy", "-bsf:v",
                     "setts=pts=PTS*2:dts=DTS*2:duration=DURATION*2", slower});
        QVERIFY(remux.waitForFinished(15000));
        QCOMPARE(remux.exitCode(), 0);

        spoolcut::Cancel cancel{false};
        spoolcut::Editor editor;
        editor.import({path});
        editor.setIndex(path, spoolcut::IndexedSource::open(path, cancel));
        editor.apply(editor.prepareFps(spoolcut::TimeBase{30, 1}));
        editor.insertSource("source-1", 0);
        editor.insertSource("source-1", 1);
        const auto before = editor.project().clips;
        const auto saved = directory.filePath("fps-alternative.json");
        editor.save(saved);

        Window window;
        QSignalSpy idle(&window, &Window::idle);
        window.show();
        QVERIFY(window.openProject(saved));
        QTRY_COMPARE_WITH_TIMEOUT(idle.size(), 1, 15000);
        window.importFiles({slower});
        QTRY_COMPARE_WITH_TIMEOUT(idle.size(), 2, 15000);
        auto *bin = window.findChild<QListWidget *>();
        auto *fps = window.findChild<QComboBox *>("timelineFps");
        QVERIFY(bin && fps);
        QCOMPARE(bin->count(), 2);
        bin->setCurrentRow(1);
        QSignalSpy problems(&window, &Window::problem);
        QString details;
        const auto add = [&](QMessageBox::StandardButton choice) {
            QTimer poll;
            QElapsedTimer elapsed;
            elapsed.start();
            bool clicked = false;
            connect(&poll, &QTimer::timeout, &window, [&] {
                for (auto *dialog : window.findChildren<QMessageBox *>()) {
                    if (!dialog->isVisible() || dialog->windowTitle() != "Change timeline FPS")
                        continue;
                    auto *button = dialog->button(choice);
                    if (button && button->isVisible() && button->isEnabled()) {
                        details = dialog->text() + dialog->detailedText();
                        clicked = true;
                        poll.stop();
                        button->click();
                        return;
                    }
                }
                if (elapsed.hasExpired(3000)) {
                    if (auto *dialog = qobject_cast<QDialog *>(QApplication::activeModalWidget()))
                        dialog->reject();
                }
            });
            poll.start(10);
            emit bin->itemDoubleClicked(bin->currentItem());
            return clicked;
        };
        QVERIFY(add(QMessageBox::Cancel));
        QCOMPARE(window.clipCount(), size_t{2});
        QCOMPARE(fps->currentText(), QString("30 fps"));
        QVERIFY(details.contains("12.5 fps") && details.contains("outside the validated"));
        QVERIFY(details.contains("Clip 1") && details.contains("Clip 2"));
        QVERIFY(add(QMessageBox::Yes));
        QCOMPARE(problems.size(), 0);
        QCOMPARE(window.clipCount(), size_t{3});
        QCOMPARE(fps->currentText(), QString("12.5 fps"));
        const auto actions = window.findChildren<QAction *>();
        const auto undo = std::find_if(actions.begin(), actions.end(), [](const QAction *action) {
            return action->text() == "Undo";
        });
        QVERIFY(undo != actions.end() && (*undo)->isEnabled());
        (*undo)->trigger();
        QCOMPARE(window.clipCount(), size_t{2});
        QCOMPARE(fps->currentText(), QString("30 fps"));
        QVERIFY(window.saveProject(saved));
        QCOMPARE(spoolcut::Project::load(saved).clips, before);
        window.close();
    }

    void previewLifecycle() {
        QTemporaryDir directory(QDir::tempPath() + "/SpoolCut ü clips-XXXXXX");
        QVERIFY(directory.isValid());
        const QString avc = makeMedia(directory, "01 kırmızı H264.mp4", "red", false);
        const QString red = makeMedia(directory, "02 kırmızı HEVC.mp4", "red", true);
        const QString blue = makeMedia(directory, "03 mavi HEVC.mp4", "blue", true);
        QVERIFY(!avc.isEmpty() && !red.isEmpty() && !blue.isEmpty());

        {
            Window closingDuringImport;
            closingDuringImport.importFiles({avc, red, blue});
        }

        for (int repeat = 0; repeat < 2; ++repeat) {
            Window window;
            QSignalSpy failures(&window, &Window::problem);
            QSignalSpy frames(window.preview(), &Preview::frameDrawn);
            QSignalSpy audio(window.preview(), &Preview::audioChanged);
            window.show();
            window.importFiles({red, blue}, true);
            QTRY_COMPARE_WITH_TIMEOUT(window.clipCount(), 2, 10000);
            QTRY_VERIFY_WITH_TIMEOUT(!frames.isEmpty() && !audio.isEmpty(), 12000);
            const QString renderer = window.preview()->renderer();
            QVERIFY2(!renderer.isEmpty(), "No renderer came up");
            std::fprintf(stdout, "Preview renderer: %s\n", qPrintable(window.preview()->toolTip()));
            std::fflush(stdout);
            if (qEnvironmentVariable("SPOOLCUT_QT_PREVIEW") == "software")
                QCOMPARE(renderer, QString("Software"));
#ifdef Q_OS_WIN
            if (qEnvironmentVariable("SPOOLCUT_QT_PREVIEW") == "auto") {
                QCOMPARE(renderer, QString("Software"));
                QVERIFY(window.preview()->findChild<QOpenGLWidget *>() == nullptr);
            }
#endif
            if (renderer.startsWith("OpenGL")) {
                QCOMPARE(window.preview()->activeRenderer(), QString("OpenGL"));
                QVERIFY(!window.preview()->openGlRenderer().isEmpty());
                QVERIFY(!window.preview()->openGlVersion().isEmpty());
            } else {
                QCOMPARE(window.preview()->activeRenderer(), QString("Software"));
                QVERIFY(window.preview()->openGlRenderer().isEmpty());
                QVERIFY(window.preview()->openGlVersion().isEmpty());
            }
            if (qEnvironmentVariableIsSet("SPOOLCUT_QT_REQUIRE_OPENGL")
                && qEnvironmentVariable("SPOOLCUT_QT_PREVIEW") != "software")
                QVERIFY2(renderer.startsWith("OpenGL"), qPrintable(renderer));
            if (qEnvironmentVariableIsSet("SPOOLCUT_QT_REQUIRE_FALLBACK")
                && qEnvironmentVariable("SPOOLCUT_QT_PREVIEW") != "software") {
                QCOMPARE(renderer, QString("Software"));
                QVERIFY(window.preview()->toolTip().contains("fallback"));
            }

            auto color = [&] {
                auto *gl = window.preview()->findChild<QOpenGLWidget *>();
                const auto shot = gl ? gl->grabFramebuffer() : window.preview()->grab().toImage();
                return shot.pixelColor(shot.width() / 2, shot.height() / 2);
            };
            // Grabbing the widget can render a new frame. Read both channels
            // from the same image and avoid re-evaluating a successful sample.
            const auto redShown = [&] {
                const auto pixel = color();
                return pixel.red() > 180 && pixel.blue() < 70;
            };
            const auto blueShown = [&] {
                const auto pixel = color();
                return pixel.blue() > 180 && pixel.red() < 70;
            };
            QVERIFY(QTest::qWaitFor(redShown, 3000));
            window.togglePlayback();
            QTRY_VERIFY_WITH_TIMEOUT(window.preview()->position() > 0.20, 5000);
            if (renderer == "Software") {
                for (const auto sample : {0.65, 1.35, 2.25}) {
                    QTRY_VERIFY_WITH_TIMEOUT(window.preview()->position() >= sample, 5000);
                    QVERIFY(redShown());
                }
            }

            window.scrub(3.6);
            QTest::qWait(120);
            QElapsedTimer join;
            const auto ended = connect(window.preview(), &Preview::ended, &window, [&] { join.start(); });
            window.togglePlayback();
            QTRY_VERIFY_WITH_TIMEOUT(join.isValid(), 5000);
            QVERIFY(QTest::qWaitFor(blueShown, 5000));
            std::fprintf(stdout, "Automatic join to visible frame: %lld ms\n",
                         static_cast<long long>(join.elapsed()));
            std::fflush(stdout);
            disconnect(ended);

            for (int i = 0; i < 20; ++i) {
                window.scrub(i % 2 ? 7.0 - i * 0.06 : 1.5 + i * 0.04);
                window.resize(850 + i * 9, 570 + i * 4);
                QTest::qWait(12);
            }
            QSignalSpy positions(window.preview(), &Preview::positionChanged);
            window.scrub(5.25);
            QVERIFY(QTest::qWaitFor(blueShown, 10000));
            QTRY_VERIFY_WITH_TIMEOUT(!positions.isEmpty()
                && qAbs(positions.last().at(0).toDouble() - 1.25) < 0.12, 5000);
            QTest::qWait(160); // Allow the seek to settle on a decoded frame timestamp.
            const double paused = window.preview()->position();
            QTest::qWait(160);
            QCOMPARE(window.preview()->position(), paused);
            window.scrub(0.75);
            QVERIFY(QTest::qWaitFor(redShown, 10000));
            QCOMPARE(failures.size(), 0);
            window.clear();
            QCOMPARE(window.clipCount(), 0);
            window.importFiles({avc}, true);
            QTRY_COMPARE_WITH_TIMEOUT(window.clipCount(), 1, 10000);
            QVERIFY(QTest::qWaitFor(redShown, 10000));
            window.clear();
            window.close();
        }
    }
};

QTEST_MAIN(DesktopTest)
#include "desktop_test.moc"
