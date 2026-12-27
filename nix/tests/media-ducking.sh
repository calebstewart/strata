# Media ducking (#536) end to end, in a PipeWire and WirePlumber of the
# test's own: a private runtime dir, two null sinks, and the role sinks and
# WirePlumber settings that notifications.sound.duckMedia writes
# (nix/media-roles.nix), run as strata-media-roles.service runs them. It
# never connects to a session's PipeWire.
#
# Takes: ROLES_CONF (the loopbacks, for `pipewire -c`), WP_FRAGMENT (the
# wireplumber.conf.d fragment), PULSE_FRAGMENT (the pipewire-pulse.conf.d
# fragment, or "" with no untaggedRole), WP_CONF (the stock
# wireplumber.conf), EXPECT_LEVEL (the duck level, as %.2f), and pipewire,
# pipewire-pulse, pw-cat, pw-loopback, pw-dump, wireplumber, wpctl, pacat
# and jq on PATH.
set -eu

tmp=$(mktemp -d)
export XDG_RUNTIME_DIR="$tmp/run" PIPEWIRE_RUNTIME_DIR="$tmp/run"
export HOME="$tmp/home" XDG_CONFIG_HOME="$tmp/config" XDG_STATE_HOME="$tmp/state"
export DBUS_SESSION_BUS_ADDRESS="unix:path=$tmp/no-bus"
export PIPEWIRE_DEBUG=2 WIREPLUMBER_DEBUG=2
mkdir -p "$XDG_RUNTIME_DIR" "$HOME" "$XDG_CONFIG_HOME" "$XDG_STATE_HOME"
chmod 700 "$XDG_RUNTIME_DIR"

pids=""
cleanup() {
  for p in $pids; do kill "$p" 2>/dev/null || true; done
  wait 2>/dev/null || true
}
trap cleanup EXIT

# The server: two null sinks (a and b, a the default by priority) and a
# driver, nothing else.
cat >"$tmp/server.conf" <<'EOF'
context.properties = {
  core.daemon = true
  core.name = pipewire-0
  support.dbus = false
  default.clock.rate = 48000
}
context.spa-libs = {
  audio.convert.* = audioconvert/libspa-audioconvert
  audio.adapt = audioconvert/libspa-audioconvert
  support.* = support/libspa-support
}
context.modules = [
  { name = libpipewire-module-rt, args = {}, flags = [ ifexists nofail ] }
  { name = libpipewire-module-protocol-native }
  { name = libpipewire-module-metadata }
  { name = libpipewire-module-spa-node-factory }
  { name = libpipewire-module-client-node }
  { name = libpipewire-module-access }
  { name = libpipewire-module-adapter }
  { name = libpipewire-module-link-factory }
]
context.objects = [
  { factory = spa-node-factory
    args = { factory.name = support.node.driver, node.name = Dummy-Driver,
             node.group = pipewire.dummy, priority.driver = 20000 } }
  { factory = adapter
    args = { factory.name = support.null-audio-sink, node.name = test.a,
             node.description = "Test A", media.class = Audio/Sink,
             audio.position = [ FL FR ], priority.session = 1000,
             priority.driver = 1000, object.linger = true } }
  { factory = adapter
    args = { factory.name = support.null-audio-sink, node.name = test.b,
             node.description = "Test B", media.class = Audio/Sink,
             audio.position = [ FL FR ], priority.session = 900,
             priority.driver = 900, object.linger = true } }
]
EOF

# A stream from pw-cat, raw silence until killed, with the role given.
stream() {
  pw-cat --playback --raw --format s16 --rate 48000 --channels 2 \
    --media-role "$2" -P "{ node.name = \"$1\" }" /dev/zero >"$tmp/$1.log" 2>&1 &
  echo $!
}
# A stream with no media.role at all, as Chrome's: pw-cat always sets one
# (Music by default, or "" when asked for none), so the output side of a
# pw-loopback, whose input is a sink of its own nothing plays into.
untagged_stream() {
  pw-loopback -n "$1" -i "{ node.name = \"$1.in\", media.class = Audio/Sink }" \
    -o "{ node.name = \"$1\" }" >"$tmp/$1.log" 2>&1 &
  echo $!
}

# A PulseAudio client's stream, as Chrome's: no role, or the PulseAudio
# role given (pipewire-pulse maps it: phone is Communication).
pulse_stream() {
  pacat --playback --raw --format s16le --rate 48000 --channels 2 \
    --property=node.name="$1" ${2:+--property=media.role="$2"} /dev/zero >"$tmp/$1.log" 2>&1 &
  echo $!
}

dump() { pw-dump 2>/dev/null; }
node_id() { dump | jq -r --arg n "$1" '.[] | select(.type == "PipeWire:Interface:Node" and .info.props["node.name"] == $n) | .id' | head -n1; }
# The names of the nodes `name`'s output links into.
linked_to() {
  dump | jq -r --arg n "$1" '
    (map(select(.type == "PipeWire:Interface:Node")) | map({key: (.id | tostring), value: .info.props["node.name"]}) | from_entries) as $names
    | .[] | select(.type == "PipeWire:Interface:Link")
    | select($names[.info["output-node-id"] | tostring] == $n)
    | $names[.info["input-node-id"] | tostring]' | sort -u
}
volume() {
  dump | jq -r --arg n "$1" '.[] | select(.type == "PipeWire:Interface:Node" and .info.props["node.name"] == $n)
    | [.info.params.Props[]? | .volume? // empty] | first // "none"'
}
role() { dump | jq -r --arg n "$1" '.[] | select(.type == "PipeWire:Interface:Node" and .info.props["node.name"] == $n) | .info.props["media.role"] // "none"'; }
state() { dump | jq -r --arg n "$1" '.[] | select(.type == "PipeWire:Interface:Node" and .info.props["node.name"] == $n) | .info.state'; }

# Waits up to 10 s for `$@` to print `want`.
wait_for() {
  want=$1
  shift
  for _ in $(seq 100); do
    got=$("$@" || true)
    [ "$got" = "$want" ] && return 0
    sleep 0.1
  done
  echo "FAIL: $* printed '$got', wanted '$want'" >&2
  echo "--- wireplumber log (tail)" >&2
  tail -n 40 "$tmp/wireplumber.log" >&2 || true
  exit 1
}
# Holds for 2 s: `$@` prints `want` throughout.
holds() {
  want=$1
  shift
  for _ in $(seq 20); do
    got=$("$@" || true)
    if [ "$got" != "$want" ]; then
      echo "FAIL: $* printed '$got', wanted '$want' throughout" >&2
      exit 1
    fi
    sleep 0.1
  done
}
close_to() {
  v=$("$@")
  case $v in none | "") echo none ;; *) awk -v v="$v" 'BEGIN { printf "%.2f\n", v }' ;; esac
}

pipewire -c "$tmp/server.conf" >"$tmp/pipewire.log" 2>&1 &
pids="$pids $!"
wait_for yes sh -c "[ -S '$XDG_RUNTIME_DIR/pipewire-0' ] && echo yes"

# WirePlumber with the stock config and strata's fragment, policy only (no
# hardware monitors, logind or portal). With its stream state, in the
# test's own XDG_STATE_HOME: a ducked volume must not be saved.
mkdir -p "$tmp/wp/wireplumber.conf.d"
cp "$WP_CONF" "$tmp/wp/wireplumber.conf"
cp "$WP_FRAGMENT" "$tmp/wp/wireplumber.conf.d/50-strata-media-roles.conf"
cat >"$tmp/wp/wireplumber.conf.d/10-test.conf" <<'EOF'
wireplumber.profiles = {
  strata-test = { inherits = [ policy, mixin.systemwide-session ] }
}
EOF
WIREPLUMBER_CONFIG_DIR="$tmp/wp" WIREPLUMBER_DEBUG="s-linking:4,2" \
  wireplumber -p strata-test >"$tmp/wireplumber.log" 2>&1 &
pids="$pids $!"
wait_for test.a sh -c "wpctl inspect @DEFAULT_AUDIO_SINK@ 2>/dev/null | sed -n 's/.*node.name = \"\\(.*\\)\"/\\1/p'"

# pipewire-pulse with the stock config and strata's fragment, from
# XDG_CONFIG_HOME as home-manager writes it.
if [ -n "$PULSE_FRAGMENT" ]; then
  mkdir -p "$XDG_CONFIG_HOME/pipewire/pipewire-pulse.conf.d"
  cp "$PULSE_FRAGMENT" "$XDG_CONFIG_HOME/pipewire/pipewire-pulse.conf.d/50-strata-media-roles.conf"
fi
pipewire-pulse >"$tmp/pipewire-pulse.log" 2>&1 &
pids="$pids $!"
wait_for yes sh -c "[ -S '$XDG_RUNTIME_DIR/pulse/native' ] && echo yes"

# The role sinks, as strata-media-roles.service runs them.
start_roles() {
  pipewire -c "$ROLES_CONF" >>"$tmp/roles.log" 2>&1 &
  roles=$!
  pids="$pids $roles"
  for _ in $(seq 100); do
    [ -n "$(node_id strata.role.media.out)" ] && [ -n "$(node_id strata.role.notification.out)" ] && return 0
    sleep 0.1
  done
  echo "FAIL: no role sinks" >&2
  cat "$tmp/roles.log" >&2
  exit 1
}
start_roles

echo "the role sinks never become the default"
wait_for test.a sh -c "wpctl inspect @DEFAULT_AUDIO_SINK@ 2>/dev/null | sed -n 's/.*node.name = \"\\(.*\\)\"/\\1/p'"

echo "the loopbacks' outputs follow the default sink"
wait_for test.a linked_to strata.role.media.out
wait_for test.a linked_to strata.role.notification.out

echo "a filter's or loopback's untagged output stays on the default sink"
untagged=$(untagged_stream test.untagged)
pids="$pids $untagged"
wait_for none role test.untagged
wait_for test.a linked_to test.untagged
holds test.a linked_to test.untagged

pulse=$(pulse_stream test.pulse)
pids="$pids $pulse"
if [ -n "$PULSE_FRAGMENT" ]; then
  echo "an untagged PulseAudio stream (Chrome's) goes through the media sink (untaggedRole)"
  wait_for strata.role.media linked_to test.pulse
else
  echo "with no untaggedRole, an untagged PulseAudio stream goes straight to the default sink"
  wait_for none role test.pulse
  wait_for test.a linked_to test.pulse
fi
echo "a PulseAudio call (phone) keeps its role and the default sink"
phone=$(pulse_stream test.phone phone)
pids="$pids $phone"
wait_for Communication role test.phone
wait_for test.a linked_to test.phone
kill "$phone"
wait_for 1.00 close_to volume strata.role.media.out

echo "a Music stream goes through it too"
music=$(stream test.music Music)
pids="$pids $music"
wait_for strata.role.media linked_to test.music

echo "so does a Game stream (duckMedia.roles)"
game=$(stream test.game Game)
pids="$pids $game"
wait_for strata.role.media linked_to test.game
kill "$game"

echo "a Communication stream goes straight to the default sink"
call=$(stream test.call Communication)
pids="$pids $call"
wait_for test.a linked_to test.call

echo "a feedback (Accessibility) stream does not duck"
feedback=$(stream test.feedback Accessibility)
pids="$pids $feedback"
wait_for test.a linked_to test.feedback
holds 1.00 close_to volume strata.role.media.out
kill "$feedback"

echo "a Notification stream ducks media to the level"
notify=$(stream test.notify Notification)
pids="$pids $notify"
wait_for strata.role.notification linked_to test.notify
wait_for "$EXPECT_LEVEL" close_to volume strata.role.media.out

echo "and its end restores it"
kill "$notify"
wait_for 1.00 close_to volume strata.role.media.out

echo "role sinks restarted mid-duck come back at full level"
notify=$(stream test.notify2 Notification)
pids="$pids $notify"
wait_for "$EXPECT_LEVEL" close_to volume strata.role.media.out
kill "$roles"
wait_for "" node_id strata.role.media.out
kill "$notify"
start_roles
wait_for strata.role.media linked_to test.music
wait_for 1.00 close_to volume strata.role.media.out
holds 1.00 close_to volume strata.role.media.out

echo "a new default sink takes the outputs with it"
wpctl set-default "$(node_id test.b)" 2>/dev/null
wait_for test.b linked_to strata.role.media.out
wait_for test.b linked_to strata.role.notification.out
wait_for strata.role.media linked_to test.music

echo "with nothing playing, the real sink suspends"
kill "$untagged" "$pulse" "$music" "$call"
wait_for suspended state test.b

echo "stopping the role sinks sends streams straight to the default"
kill "$roles"
music=$(stream test.music2 Music)
pids="$pids $music"
wait_for test.b linked_to test.music2

echo "media-ducking: all passed"
