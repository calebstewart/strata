# Media ducking (#536, `notifications.sound.duckMedia`): the role sinks
# WirePlumber's role-based linking policy acts on
# (linking/rescan-media-role-links.lua), and its settings. Shared by the
# home-manager module (hm/notifications.nix) and the media-ducking check,
# so the check runs exactly what the module writes.
#
# Two module-loopback sinks: media streams (`roles`) link into one, strata's
# notification sounds (media.role Notification) into the other. When a
# Notification stream links, WirePlumber sets the media loopback's output
# stream to `level`, and back to 1.0 once it ends. The duck is on that
# output only: never the device (the volume keys) nor an app's own stream
# (its slider). Nothing names a device: each loopback's output follows the
# default sink, as any stream does (find-media-role-sink-target.lua steps
# aside without policy.role-based.preferred-target).
{
  lib,
  roles,
  level,
  untaggedRole,
}:
let
  loopback =
    {
      name,
      description,
      intendedRoles,
      priority,
      lowerPriority,
    }:
    {
      name = "libpipewire-module-loopback";
      args = {
        "node.description" = description;
        "capture.props" = {
          "node.name" = "strata.role.${name}";
          "media.class" = "Audio/Sink";
          "audio.position" = [
            "FL"
            "FR"
          ];
          "device.intended-roles" = intendedRoles;
          # Without it the policy ignores the sink and nothing ducks.
          "policy.role-based.target" = true;
          "policy.role-based.priority" = priority;
          "policy.role-based.action.same-priority" = "mix";
          # The action is read from the higher-priority link, so it is
          # the notification sink's that ducks the media sink.
          "policy.role-based.action.lower-priority" = lowerPriority;
          # Never chosen as the default sink while a real one exists.
          "priority.session" = 0;
          "priority.driver" = 0;
          # Idle, it lets the real sink suspend.
          "node.passive" = true;
        };
        "playback.props" = {
          "node.name" = "strata.role.${name}.out";
          "node.passive" = true;
          # A role of its own, so `untaggedRole` does not make the output
          # a media stream too (canLink refuses that link anyway).
          "media.role" = "Loopback";
        };
      };
    };
in
{
  # For `pipewire -c`: a client of the user's PipeWire, as filter-chain.conf
  # is, with the two loopbacks and nothing else.
  pipewire = builtins.toJSON {
    "context.properties" = {
      "log.level" = 2;
    };
    "context.spa-libs" = {
      "audio.convert.*" = "audioconvert/libspa-audioconvert";
      "support.*" = "support/libspa-support";
    };
    "context.modules" = [
      {
        name = "libpipewire-module-rt";
        args = { };
        flags = [
          "ifexists"
          "nofail"
        ];
      }
      { name = "libpipewire-module-protocol-native"; }
      { name = "libpipewire-module-client-node"; }
      { name = "libpipewire-module-adapter"; }
      (loopback {
        name = "media";
        description = "strata: media";
        intendedRoles = roles;
        priority = 10;
        lowerPriority = "mix";
      })
      (loopback {
        name = "notification";
        description = "strata: notification sounds";
        intendedRoles = [ "Notification" ];
        priority = 50;
        lowerPriority = "duck";
      })
    ];
  };

  # A wireplumber.conf.d fragment, read when WirePlumber starts.
  wireplumber = builtins.toJSON {
    "wireplumber.settings" = {
      "linking.role-based.duck-level" = level;
    }
    // lib.optionalAttrs (untaggedRole != null) {
      "node.stream.default-media-role" = untaggedRole;
    };
  };
}
