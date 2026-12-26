#!/usr/bin/env python3
"""Verify native Win32 clip shortcuts on the relocated portable editor."""

import argparse
import ctypes as c
from ctypes import wintypes as w
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import time


class Desktop:
    def __init__(self):
        self.user = c.WinDLL("user32", use_last_error=True)
        # Use per-monitor DPI awareness so native client and screen positions
        # are interpreted consistently when clicking the timeline.
        self.user.SetProcessDpiAwarenessContext.argtypes = [w.HANDLE]
        self.user.SetProcessDpiAwarenessContext(w.HANDLE(-4))
        self.user.FindWindowW.argtypes = [w.LPCWSTR, w.LPCWSTR]
        self.user.FindWindowW.restype = w.HWND
        self.user.SetForegroundWindow.argtypes = [w.HWND]
        self.user.GetForegroundWindow.restype = w.HWND
        self.user.GetDpiForWindow.argtypes = [w.HWND]
        self.user.GetClientRect.argtypes = [w.HWND, c.POINTER(w.RECT)]
        self.user.ClientToScreen.argtypes = [w.HWND, c.POINTER(w.POINT)]
        self.user.PostMessageW.argtypes = [w.HWND, w.UINT, w.WPARAM, w.LPARAM]
        self.user.mouse_event.argtypes = [w.DWORD, w.DWORD, w.DWORD, w.DWORD, w.WPARAM]
        self.user.keybd_event.argtypes = [w.BYTE, w.BYTE, w.DWORD, w.WPARAM]

    def locate(self, process):
        until = time.monotonic() + 25
        while time.monotonic() < until and process.poll() is None:
            window = self.user.FindWindowW(None, "SpoolCut")
            if window:
                return window
            time.sleep(0.15)
        raise RuntimeError("The portable editor did not open a Win32 window")

    def select_clip(self, window):
        scale = self.user.GetDpiForWindow(window) / 96
        rect = w.RECT()
        if not self.user.GetClientRect(window, c.byref(rect)):
            raise c.WinError(c.get_last_error())
        # The timeline is pinned to the bottom of the actual client area.
        # The host can clamp the requested initial window to its work area.
        point = w.POINT(round(160 * scale), rect.bottom - round(96 * scale))
        print(f"Win32 client {rect.right} × {rect.bottom}, scale {scale:.2f}, "
              f"timeline point ({point.x}, {point.y})", flush=True)
        if not self.user.ClientToScreen(window, c.byref(point)):
            raise c.WinError(c.get_last_error())
        self.user.SetForegroundWindow(window)
        if not self.user.SetCursorPos(point.x, point.y):
            raise c.WinError(c.get_last_error())
        time.sleep(0.15)
        self.user.mouse_event(2, 0, 0, 0, 0)
        self.user.mouse_event(4, 0, 0, 0, 0)
        time.sleep(0.1)
        if self.user.GetForegroundWindow() != window:
            raise RuntimeError("SpoolCut could not receive Win32 foreground input")

    def import_media(self, window, project, source, document):
        """Exercise the bin button and verify the saved bin after native selection."""
        scale = self.user.GetDpiForWindow(window) / 96
        point = w.POINT(round(125 * scale), round(71 * scale))
        if not self.user.ClientToScreen(window, c.byref(point)):
            raise c.WinError(c.get_last_error())
        if not self.user.SetCursorPos(point.x, point.y):
            raise c.WinError(c.get_last_error())
        time.sleep(0.2)
        self.user.mouse_event(2, 0, 0, 0, 0)
        self.user.mouse_event(4, 0, 0, 0, 0)
        until = time.monotonic() + 15
        while time.monotonic() < until:
            dialog = self.user.FindWindowW("#32770", "Import Media")
            if dialog and self.user.GetForegroundWindow() == dialog:
                break
            time.sleep(0.1)
        else:
            raise RuntimeError("Media Bin Import did not open the expected picker")

        # Address the filename field in the editor's own common file dialog.
        # Avoid changing the system clipboard or sending paths to other apps.
        self.user.GetWindowThreadProcessId.argtypes = [w.HWND, c.POINTER(w.DWORD)]
        owner = w.DWORD()
        picker = w.DWORD()
        self.user.GetWindowThreadProcessId(window, c.byref(owner))
        self.user.GetWindowThreadProcessId(dialog, c.byref(picker))
        if not owner.value or picker.value != owner.value:
            raise RuntimeError("Unexpected file picker owner")
        # The modern picker wraps the filename edit in a combo box.
        # Typing into the initially focused edit lets the shell process
        # filename changes and enable Open without control-ID assumptions.
        class Keyboard(c.Structure):
            _fields_ = [("key", w.WORD), ("scan", w.WORD), ("flags", w.DWORD),
                        ("time", w.DWORD), ("extra", w.WPARAM)]

        class InputData(c.Union):
            # INPUT reserves space for MOUSEINPUT even for keyboard events.
            _fields_ = [("keyboard", Keyboard), ("mouse", c.c_byte * (32 if c.sizeof(c.c_void_p) == 8 else 24))]

        class Input(c.Structure):
            _fields_ = [("kind", w.DWORD), ("data", InputData)]

        self.user.SendInput.argtypes = [w.UINT, c.POINTER(Input), c.c_int]
        time.sleep(0.6)
        if self.user.GetForegroundWindow() != dialog:
            raise RuntimeError("Import picker lost focus")
        self.control_key("a")
        units = memoryview(str(source).encode("utf-16-le")).cast("H")
        events = [Input(1, InputData(keyboard=Keyboard(0, unit, flags, 0, 0)))
                  for unit in units for flags in (4, 6)]
        batch = (Input * len(events))(*events)
        if self.user.SendInput(len(batch), batch, c.sizeof(Input)) != len(batch):
            raise c.WinError(c.get_last_error())
        time.sleep(0.6)
        if self.user.GetForegroundWindow() != dialog:
            raise RuntimeError("Import picker lost focus before confirming")
        self.user.keybd_event(0x0D, 0, 0, 0)
        self.user.keybd_event(0x0D, 0, 2, 0)
        self.user.IsWindowVisible.argtypes = [w.HWND]
        until = time.monotonic() + 10
        while self.user.IsWindowVisible(dialog):
            if time.monotonic() >= until:
                raise RuntimeError("Native picker did not accept the filename")
            time.sleep(0.2)
        self.user.SetForegroundWindow(window)
        until = time.monotonic() + 20
        actual = document
        while time.monotonic() < until:
            if self.user.GetForegroundWindow() == window:
                self.control_key("s")
                actual = json.loads(project.read_text(encoding="utf-8"))
                if any((project.parent / item).resolve() == source.resolve()
                       for item in actual["sources"].values()):
                    assert actual["clips"] == document["clips"]
                    print("Media Bin Import added the selected source and preserved cuts.")
                    return
            time.sleep(0.5)
        raise RuntimeError(f"Import not confirmed after dialog closed. Saved project: {actual}")

    def delete(self, window):
        if self.user.GetForegroundWindow() != window:
            raise RuntimeError("Editor lost focus before Delete")
        self.user.keybd_event(0x2E, 0, 1, 0)
        self.user.keybd_event(0x2E, 0, 3, 0)
        time.sleep(0.25)

    def capture_controls(self, window, directory):
        """Collect candidate-only native evidence on the isolated CI desktop."""
        scale = self.user.GetDpiForWindow(window) / 96
        rect = w.RECT()

        def size():
            if not self.user.GetClientRect(window, c.byref(rect)):
                raise c.WinError(c.get_last_error())
            return rect.right / scale, rect.bottom / scale

        def click(x, y):
            if self.user.GetForegroundWindow() != window:
                raise RuntimeError("Lost editor focus")
            point = w.POINT(round(x * scale), round(y * scale))
            if not self.user.ClientToScreen(window, c.byref(point)):
                raise c.WinError(c.get_last_error())
            self.user.SetCursorPos(point.x, point.y)
            time.sleep(0.2)
            self.user.mouse_event(2, 0, 0, 0, 0)
            self.user.mouse_event(4, 0, 0, 0, 0)
            time.sleep(0.4)

        def capture(name):
            size()
            point = w.POINT(0, 0)
            if not self.user.ClientToScreen(window, c.byref(point)):
                raise c.WinError(c.get_last_error())
            if self.user.GetForegroundWindow() != window:
                raise RuntimeError("Expected the editor client in the foreground")
            shell = Path(os.environ["SystemRoot"]) / "System32/WindowsPowerShell/v1.0/powershell.exe"
            subprocess.run([shell, "-NoProfile", "-NonInteractive", "-Command", f"""
                $ErrorActionPreference = 'Stop'
                Add-Type -AssemblyName System.Drawing
                $image = [Drawing.Bitmap]::new({rect.right}, {rect.bottom})
                $g = [Drawing.Graphics]::FromImage($image)
                $g.CopyFromScreen({point.x},{point.y},0,0,$image.Size)
                $image.Save((Join-Path $pwd '{name}.png'),[Drawing.Imaging.ImageFormat]::Png)
            """], cwd=directory, check=True, timeout=20)

        width, height = size()
        click(width * 0.72, height - 210)
        self.user.keybd_event(ord("M"), 0, 0, 0)
        self.user.keybd_event(ord("M"), 0, 2, 0)
        time.sleep(0.6)
        capture("fit")
        click(12, height - 210)
        for _ in range(3):
            click(141, height - 236)
        capture("zoom")
        click(105, height - 375)
        capture("marker")
        self.user.MoveWindow.argtypes = [w.HWND, c.c_int, c.c_int, c.c_int, c.c_int, w.BOOL]
        self.user.MoveWindow(window, 0, 0, round(900 * scale), round(640 * scale), True)
        time.sleep(0.6)
        click(129, 12)
        click(155, 41)
        capture("about-resized")
        self.control_key("z")

    def control_key(self, character):
        key = ord(character.upper())
        self.user.keybd_event(0x11, 0, 0, 0)
        self.user.keybd_event(key, 0, 0, 0)
        self.user.keybd_event(key, 0, 2, 0)
        self.user.keybd_event(0x11, 0, 2, 0)
        time.sleep(0.15)

    def save(self, project, expected):
        self.control_key("s")
        until = time.monotonic() + 8
        while time.monotonic() < until:
            actual = json.loads(project.read_text(encoding="utf-8"))
            # Seeking during control capture can change the saved position.
            # Validate it separately while comparing every edit exactly.
            position = actual.get("playhead")
            if (isinstance(position, list) and len(position) == 2
                    and all(type(part) is int for part in position)
                    and position[0] >= 0 and position[1] > 0
                    and actual == dict(expected, playhead=position)):
                return
            time.sleep(0.1)
        raise RuntimeError(f"Saved timeline did not match {expected}. Actual: {actual}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("exe", type=Path)
    parser.add_argument("fixture", type=Path)
    parser.add_argument("--controls", type=Path)
    args = parser.parse_args()
    desktop = Desktop()
    with tempfile.TemporaryDirectory(prefix="spoolcut-win32-") as directory:
        project = Path(directory) / "Clipboard ü.spoolcut.json"
        fixture = project.with_name("Source ü.mp4")
        shutil.copyfile(args.fixture, fixture)
        clip = {"source": "sample", "in_pts": 0, "out_pts": 48000}
        document = {
            "sources": {"sample": fixture.name},
            "clips": [clip],
            "timeline_fps": {"mode": "manual", "rate": "30/1"},
        }
        project.write_text(json.dumps(document), encoding="utf-8")
        duplicate = dict(document, clips=[clip, clip])
        env = dict(os.environ, SPOOLCUT_EGUI_GUI="software", SPOOLCUT_EGUI_VIDEO="software",
                   SPOOLCUT_EGUI_MUTE="1")
        with subprocess.Popen([args.exe.resolve(), project], env=env) as process:
            window = None
            try:
                window = desktop.locate(process)
                time.sleep(2)
                desktop.select_clip(window)
                # Duplicate selects the fresh second instance. Ctrl-click
                # the first, then verify one deletion and two atomic undos.
                desktop.control_key("d")
                desktop.save(project, duplicate)
                desktop.user.keybd_event(0x11, 0, 0, 0)
                try:
                    desktop.select_clip(window)
                finally:
                    desktop.user.keybd_event(0x11, 0, 2, 0)
                desktop.delete(window)
                desktop.save(project, dict(document, clips=[]))
                desktop.control_key("z")
                desktop.save(project, duplicate)
                desktop.control_key("z")
                desktop.save(project, document)
                desktop.select_clip(window)
                desktop.user.keybd_event(ord("M"), 0, 0, 0)
                desktop.user.keybd_event(ord("M"), 0, 2, 0)
                time.sleep(0.25)
                desktop.save(project, dict(document, markers=[
                    {"name": "Marker 1", "position": "0/1", "color": [255, 179, 71]}
                ]))
                desktop.control_key("z")
                desktop.save(project, document)
                desktop.control_key("c")
                desktop.control_key("v")
                desktop.save(project, duplicate)
                desktop.control_key("x")
                desktop.save(project, document)
                desktop.control_key("z")
                desktop.save(project, duplicate)
                desktop.control_key("y")
                desktop.save(project, document)
                desktop.select_clip(window)
                desktop.delete(window)
                desktop.save(project, dict(document, clips=[]))
                desktop.control_key("z")
                desktop.save(project, document)
                imported = project.with_name("Imported.mp4")
                shutil.copyfile(fixture, imported)
                desktop.import_media(window, project, imported, document)
                # The imported bin entry owns Delete even though undo
                # restored the old timeline selection immediately before.
                desktop.delete(window)
                desktop.save(project, document)
                assert imported.is_file()
                if args.controls:
                    args.controls.mkdir(exist_ok=True)
                    desktop.select_clip(window)
                    desktop.control_key("d")
                    desktop.save(project, duplicate)
                    desktop.capture_controls(window, args.controls)
                    desktop.save(project, duplicate)
                print("Delete targeted the timeline and unused bin entry independently.")
            finally:
                if window:
                    desktop.user.PostMessageW(window, 0x0010, 0, 0)
                try:
                    process.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    subprocess.run(["taskkill", "/T", "/F", "/PID", str(process.pid)], check=False)
        print("Native Win32 copy, paste, cut, undo and redo preserved exact source cuts.")


if __name__ == "__main__":
    main()
