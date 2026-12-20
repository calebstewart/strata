# Notification centre mockups

Design mockups for the notification centre (#105). The `*.html` files are the source, and `render.sh` renders each one to the `*.png` beside it. Each page sets its size with `<meta name="size">`, and rendering uses a throwaway Chromium profile. They show the intended look. They were drawn before the feature was built, and the apps and messages in them are made up.

- `drawer.png`: the drawer (`Mod+N`) down the right edge. Notifications are grouped by app; each group shows its newest 3, and "+N older" expands it. Every notification is drawn as its toast, with actions, inline reply and ×. Clear all and each app's Clear take two steps ("Clear 3?" is shown armed). The yellow numbers are notes in #105.
- `overlay.png`: the overlay's Notifications box today, and as proposed: a summary (count, apps, unread, one icon and count per app, the newest line) that opens the drawer.
