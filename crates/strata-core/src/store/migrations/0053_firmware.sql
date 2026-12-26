-- Firmware update notices (#437, firmware/mod.rs): the releases already
-- announced, so a restart of strata-core does not announce them again. A
-- row per release (`<appstream id or device id>@<version>`); `seen_ms` is
-- when fwupd last offered it, and a row it has not offered for a long
-- while is dropped.

CREATE TABLE firmware_announced (
    release TEXT PRIMARY KEY,
    seen_ms INTEGER NOT NULL
);
