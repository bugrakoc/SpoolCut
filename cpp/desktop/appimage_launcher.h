#pragma once

#include <QString>

inline constexpr auto spoolCutDesktopId = "io.github.bugrakoc.SpoolCut";

class QUrl;

bool openDesktopUrl(const QUrl &url);
QString registerAppImageLauncher();
QString installAppImageLauncher(const QString &image, const QString &dataHome);
