# The boot splash, booted (programs.strata.plymouth): a VM with its root on
# LUKS, through each of the splash's stages, with a screenshot of each in
# $out. Not a check: it boots QEMU twice and takes minutes, and what it
# shows is for the eye. `nix build .#plymouth-frames`, then look at
# result/*.png:
#
#   1-booting      the background and the line, its band sweeping
#   2-prompt       the passphrase field, no dots
#   3-typed        five dots and the cursor
#   4-checking     after Enter with a wrong passphrase: "unlocking…"
#   5-wrong        the second prompt: the error border and hint
#   6-unlocking    the right passphrase, entered
#   7-handoff      once greetd has started: the deactivated splash's
#                  last frame
#   8-quit         after strata-plymouth-handoff quit it: no session here
#                  takes the display, so its plain quit after 10 s
#
# The kernel's console is tty0 only, so Plymouth reads the keyboard there
# (send_chars) rather than the serial line, and nothing waits on console
# text: the stages are timed, by the host, since the guest's shell only
# comes up after the unlock. plymouth.debug puts Plymouth's log in
# /var/log/plymouth-debug.log, copied out when there is one.
{
  pkgs,
  nixosModule,
  # The virtual screen. 2560x1600 tries scale 2.
  width ? 1920,
  height ? 1080,
}:
pkgs.testers.runNixOSTest {
  name = "strata-plymouth-frames";

  nodes.machine =
    { lib, ... }:
    {
      imports = [ nixosModule ];

      virtualisation = {
        emptyDiskImages = [ 512 ];
        useBootLoader = true;
        useEFIBoot = true;
        mountHostNixStore = true;
        qemu.consoles = [ "tty0" ];
        qemu.options = [
          "-vga none"
          "-device virtio-vga,xres=${toString width},yres=${toString height}"
        ];
      };
      boot.loader.systemd-boot.enable = true;
      boot.loader.timeout = 0;
      boot.initrd.kernelModules = [ "virtio_gpu" ];
      # The test framework keeps ttyS0 a console, and with a serial
      # console Plymouth forces its text splash.
      boot.kernelParams = [
        "plymouth.debug"
        "plymouth.ignore-serial-consoles"
      ];

      environment.systemPackages = [ pkgs.cryptsetup ];

      # The console is tty0 here, so kernel messages bring fbcon up on
      # tty1: kept off it, the handoff's frames show what greetd leaves.
      programs.strata.plymouth = {
        enable = true;
        hideConsole = true;
      };
      # greetd, for the handoff: a session that only holds the VT.
      services.greetd = {
        enable = true;
        settings.default_session.command = "${pkgs.coreutils}/bin/sleep infinity";
      };

      specialisation.boot-luks.configuration = {
        boot.initrd.luks.devices = lib.mkVMOverride {
          cryptroot.device = "/dev/vdb";
        };
        virtualisation.rootDevice = "/dev/mapper/cryptroot";
      };
    };

  testScript =
    { nodes, ... }:
    let
      boot-luks = nodes.machine.specialisation.boot-luks.configuration.system.build.toplevel;
    in
    ''
      import time

      machine.wait_for_unit("multi-user.target")
      machine.succeed("echo -n right | cryptsetup luksFormat -q --iter-time=1 /dev/vdb -")
      machine.succeed("echo -n right | cryptsetup luksOpen -q /dev/vdb cryptroot")
      machine.succeed("mkfs.ext4 -q /dev/mapper/cryptroot")
      machine.succeed("${boot-luks}/bin/switch-to-configuration boot")
      machine.succeed("sync")
      machine.crash()

      # The guest's shell only comes up after the unlock, so until then
      # the waits are the host's.
      machine.start()
      time.sleep(9)
      machine.screenshot("1-booting")
      time.sleep(11)
      machine.screenshot("2-prompt")
      machine.send_chars("wrong")
      time.sleep(1)
      machine.screenshot("3-typed")
      machine.send_key("ret")
      time.sleep(0.3)
      machine.screenshot("4-checking")
      time.sleep(5)
      machine.screenshot("5-wrong")
      machine.send_chars("right\n")
      time.sleep(0.3)
      machine.screenshot("6-unlocking")
      machine.wait_for_unit("greetd.service")
      time.sleep(2)
      machine.screenshot("7-handoff")

      # No session here takes the display, so the handoff quits Plymouth
      # after its 10 s wait, with a plain quit: what is left on screen then.
      machine.wait_for_unit("strata-plymouth-handoff.service")
      time.sleep(1)
      machine.screenshot("8-quit")

      debug_log = machine.succeed("ls /var/log/plymouth-debug.log 2>/dev/null || true").strip()
      if debug_log:
          machine.copy_from_machine(debug_log)
          print(machine.succeed(f"grep -i -E 'script|error|parse' {debug_log} | head -50 || true"))
      print(machine.succeed("journalctl -b -u plymouth-start -u strata-plymouth-handoff -u greetd --no-pager | tail -40"))
    '';
}
