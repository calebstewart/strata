# Clipboard history

`Mod+V` brings back what you've copied since you last unlocked: text, images and files, newest first. Copies a password manager makes are never kept, and nothing ever reaches the disk.

## Everything you copied, with a preview

The history opens in the [palette](palette.md). Type to search it, and a preview of the selected clip sits under the list: the text, the image itself, or the files with their folders. `Enter` puts it back on the clipboard. `Shift+Delete` forgets it, and empties the clipboard too if it's still there. Copying something already in the list moves it to the top.

## What is never kept

- **Secrets a password manager marks**: KeePassXC, Firefox's own password manager, `wl-copy --sensitive`.
- **Copies from password-manager extensions** in Chromium: LastPass, Bitwarden and 1Password.
- **Copies made in a password manager's window**: KeePassXC, 1Password and Bitwarden.
- **Copies strata can't check.** If it can't tell where a copy came from, the copy isn't kept.
- **The contents of copied files**: only their paths.

A secret strata can't recognise, such as a password copied out of a text file, is kept like any other copy. `Shift+Delete` forgets it, and the next lock drops it anyway.

## In memory, gone at lock

The history lives in memory, with images on a tmpfs. Locking the screen drops all of it, and nothing is kept while the screen is locked. "Clear clipboard history" in the palette empties it at any time.

## On macOS

The same key and list, in memory only and dropped when the Mac locks. Copies marked as secret the way Mac password managers do it are never kept, nor are those made while one is in front, nor those from your iPhone or iPad. macOS asks once whether Strata may read what other apps copy. See [Clipboard history](../../docs/macos.md#clipboard-history) in the macOS guide.

## In the documentation

- [Clipboard history](../../docs/usage.md#clipboard-history): the keys, the preview and the size caps.
- [What is never kept](../../docs/usage.md#what-is-never-kept): every rule, and how to add a password manager.
- [Configuration: Clipboard history](../../docs/configuration.md#clipboard-history): the excluded sources and classes.
- [Design: Clipboard history](../../docs/design.md#clipboard-history): why it's in memory only.
