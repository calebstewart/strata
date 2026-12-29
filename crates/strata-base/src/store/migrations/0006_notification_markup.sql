-- Toasts as in the Phase 2 mockup (#36): bodies may carry markup, and a
-- notification may have an image and an app icon.

-- The body as the safe markup subset (notifications::markup); `body` holds
-- it as plain text. NULL for rows from before markup, whose body is plain.
ALTER TABLE notifications ADD COLUMN body_markup TEXT;
-- The notification's image as a file:// URL to a file that was an image
-- file when it arrived (notifications::image), or NULL. The older `icon`
-- column is no longer written.
ALTER TABLE notifications ADD COLUMN image TEXT;
-- A themed icon name (app_icon), or NULL.
ALTER TABLE notifications ADD COLUMN app_icon TEXT;
