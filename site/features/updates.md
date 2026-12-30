# NixOS updates

strata pairs with [nixos-update-manager](https://calebstew.art/nixos-update-manager/), a separate daemon that checks your NixOS flake for updates, builds them in the background and applies them when you say so. In strata it isn't a tray icon. It's a tile in the [overlay](overlay.md): hold Super to see whether you're up to date, how many packages an update changes, and how far its build has got.

Linux only: it updates NixOS.

## One tile, from check to switch

The tile follows an update from start to finish: "Checking…", then "142 packages" with what it will fetch and build, "Building 44%", and "Built · ready to apply". When nixos-update-manager reports how far a build has got, the tile also fills with the accent from left to right, so you can see the progress at a glance. Its list holds only what you can do at that moment. You can review the changes, build the update, or apply it: system and home now, home now and the system on the next boot, or one half alone. "Check for updates" is always last, with the time of the last check. If a build fails, the tile says "Failed" and its list offers the failure report and "Troubleshoot with Claude".

When an update needs a restart, such as a new kernel, the tile says so until you reboot.

## Your password, on strata's card

Applying the system half asks for your password through polkit, and strata's own polkit card shows the prompt. With nixos-update-manager's NixOS module installed, the prompt names the system being activated, not only "something wants to run as root".

## It stays its own project

strata doesn't install nixos-update-manager or depend on it. You add its flake beside strata's, import its home-manager module and point it at the git checkout of your configuration. It needs standalone home-manager, because it activates the system and the home separately. Without strata, or with the tile denied, it shows a tray icon instead.

## In the documentation

- [nixos-update-manager: Installation](https://calebstew.art/nixos-update-manager/installation/): the flake input, what it needs, and the system unit.
- [nixos-update-manager: Configuration](https://calebstew.art/nixos-update-manager/configuration/#strata): the Strata frontend, checks on a schedule, and building on its own.
- [Configuration: NixOS updates](../../docs/configuration.md#nixos-updates): turning on the tile, and placing it in the overlay.
- [External tiles](../../docs/external-tiles.md): the D-Bus API the tile speaks.
