gpui_platform_ios, gpui_platform_linux, gpui_platform_web: Pasted plain text loses a leading byte
order mark and gets LF line endings on iOS, on the web and next to copied files on Linux, as it did
elsewhere. iOS now also follows `ClipboardImagePreferences`, exchanges custom image formats, reads an
image next to an empty text and writes empty texts.
