# SpoolCut 0.12.0

You can now check an export before writing any files. Choose **Export**, enter a destination or use **Browse**, then select **Preflight**. Review the format, cuts, estimated output size and temporary space for each file. If you change the settings, run preflight again.

## Export and review

- **Timeline** writes one file. **Each clip** writes a numbered file for each edited clip. **Each chapter** splits at markers and includes the opening interval from zero. Chapter cuts require exact safe boundaries or clip joins. SpoolCut stops preflight if a cut is unsafe.
- **Add to queue** captures the current project and settings. You can open another project and add more jobs. Choose **File → Export queue and reports → Run queue** to start. The queue and reports last until you exit.
- Add a title, author and description. In MKV, **Embed markers as chapters** adds chapter metadata without splitting the video.
- **Save reports** records the checks performed and the final file sizes. SpoolCut verifies staged output before publication and refuses to overwrite existing files. Reports may contain local paths and tags.

Windows exports now support mapped drives that return error 1005 during path resolution. Marker names have a separate row above the time scale and stop before the next marker.

## Downloads

Choose the Linux x86-64 AppImage or Windows 11 x86-64 portable ZIP. Both include FFmpeg, FFprobe and libmpv. Source archives and SHA-256 checksums accompany the downloads.

## Testing and limitations

The approved RC2 passed 18 stream-copy scenarios on Linux and Windows. Windows retests covered the restored HEVC preview, mapped and local exports, collisions and marker labels. The Windows candidate executables had blank Windows version fields. The CLI reported the expected version.

Testing used software rendering and muted playback. Physical GPU behavior, audible playback and mixed DPI remain unverified. See the [RC2 qualification](https://github.com/bugrakoc/SpoolCut/blob/v0.12.0/docs/0.12.0-rc.2-QUALIFICATION.md) and [Windows retests](https://github.com/bugrakoc/SpoolCut/blob/v0.12.0/docs/0.12.0-rc.2-WINDOWS-QUALIFICATION.md).
