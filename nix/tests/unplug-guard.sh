# The unplug guard (#567) end to end, in a PipeWire and WirePlumber of the
# test's own: a private runtime dir, a null sink "test.a", and a
# "headphones" null sink made and destroyed with pw-cli, above test.a by
# priority so it is the default while it exists. It never connects to a
# session's PipeWire.
#
# Takes: GUARD (1 with the script and fragment, 0 for the control,
# "broken" with the fragment and a script that does not compile),
# WP_FRAGMENT (the wireplumber.conf.d fragment), GUARD_SCRIPT (the Lua
# script), WP_CONF (the stock wireplumber.conf), and pipewire, pw-cat,
# pw-cli, pw-dump, wireplumber, wpctl and jq on PATH.
set -eu

tmp=$(mktemp -d)
export XDG_RUNTIME_DIR="$tmp/run" PIPEWIRE_RUNTIME_DIR="$tmp/run"
export HOME="$tmp/home" XDG_CONFIG_HOME="$tmp/config" XDG_STATE_HOME="$tmp/state"
export XDG_DATA_HOME="$tmp/data"
export DBUS_SESSION_BUS_ADDRESS="unix:path=$tmp/no-bus"
export PIPEWIRE_DEBUG=2 WIREPLUMBER_DEBUG=2
mkdir -p "$XDG_RUNTIME_DIR" "$HOME" "$XDG_CONFIG_HOME" "$XDG_STATE_HOME" "$XDG_DATA_HOME"
chmod 700 "$XDG_RUNTIME_DIR"

pids=""
cleanup() {
  for p in $pids; do kill "$p" 2>/dev/null || true; done
  wait 2>/dev/null || true
}
trap cleanup EXIT

cat >"$tmp/server.conf" <<'CONF'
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
             priority.driver = 1000, node.virtual = false, object.linger = true } }
]
CONF

dump() { pw-dump 2>/dev/null; }
node_id() { dump | jq -r --arg n "$1" '.[] | select(.type == "PipeWire:Interface:Node" and .info.props["node.name"] == $n) | .id' | head -n1; }
# The names of the nodes `name`'s output links into; "none" for none.
linked_to() {
  got=$(dump | jq -r --arg n "$1" '
    (map(select(.type == "PipeWire:Interface:Node")) | map({key: (.id | tostring), value: .info.props["node.name"]}) | from_entries) as $names
    | .[] | select(.type == "PipeWire:Interface:Link")
    | select($names[.info["output-node-id"] | tostring] == $n)
    | $names[.info["input-node-id"] | tostring]' | sort -u)
  echo "${got:-none}"
}
has_node() { [ -n "$(node_id "$1")" ] && echo yes; }
default_sink() { wpctl inspect @DEFAULT_AUDIO_SINK@ 2>/dev/null | sed -n 's/.*node.name = "\(.*\)"/\1/p'; }

fail() {
  echo "FAIL: $*" >&2
  echo "--- the guard's lines" >&2
  grep -E "holding rescans|hold over|unplug-guard" "$tmp/wireplumber.log" >&2 || true
  echo "--- wireplumber log (tail)" >&2
  tail -n 60 "$tmp/wireplumber.log" >&2 || true
  exit 1
}
now_ms() { echo $(($(date +%s%N) / 1000000)); }
# Waits up to `ms` milliseconds (from `since`, else now) for `$@` to print
# `want`.
within() {
  ms=$1 want=$2
  shift 2
  start=${since:-$(now_ms)}
  while :; do
    got=$("$@" || true)
    [ "$got" = "$want" ] && return 0
    [ $(($(now_ms) - start)) -ge "$ms" ] && break
    sleep 0.05
  done
  fail "$* printed '$got', wanted '$want' within $ms ms"
}
# `$@` prints `want` until `ms` milliseconds after `since`.
holds() {
  ms=$1 want=$2
  shift 2
  while [ $(($(now_ms) - since)) -lt "$ms" ]; do
    got=$("$@" || true)
    [ "$got" = "$want" ] || fail "$* printed '$got' $(($(now_ms) - since)) ms in, wanted '$want' throughout"
    sleep 0.05
  done
}

# A null sink like a headset: lingering, so it outlives pw-cli, until
# destroyed. Its device.id says which (pretend) device it belongs to.
add_sink() {
  pw-cli create-node adapter "{ factory.name = support.null-audio-sink, node.name = $1,
    media.class = Audio/Sink, audio.position = [ FL FR ], priority.session = $2,
    priority.driver = $2, node.virtual = false, device.id = ${3:-900},
    object.linger = true }" >>"$tmp/pw-cli.log" 2>&1
  since='' within 5000 yes has_node "$1"
}
remove_sink() {
  pw-cli destroy "$(node_id "$1")" >>"$tmp/pw-cli.log" 2>&1
}

pipewire -c "$tmp/server.conf" >"$tmp/pipewire.log" 2>&1 &
pids="$pids $!"
since='' within 10000 yes sh -c "[ -S '$XDG_RUNTIME_DIR/pipewire-0' ] && echo yes"

mkdir -p "$tmp/wp/wireplumber.conf.d"
cp "$WP_CONF" "$tmp/wp/wireplumber.conf"
cat >"$tmp/wp/wireplumber.conf.d/10-test.conf" <<'CONF'
wireplumber.profiles = {
  strata-test = { inherits = [ policy, mixin.systemwide-session ] }
}
CONF
if [ "$GUARD" != 0 ]; then
  # As the module writes them: the script under XDG_DATA_HOME, the fragment
  # in wireplumber.conf.d.
  mkdir -p "$XDG_DATA_HOME/wireplumber/scripts/strata"
  if [ "$GUARD" = broken ]; then
    echo 'this is not lua (' >"$XDG_DATA_HOME/wireplumber/scripts/strata/unplug-guard.lua"
  else
    cp "$GUARD_SCRIPT" "$XDG_DATA_HOME/wireplumber/scripts/strata/unplug-guard.lua"
  fi
  cp "$WP_FRAGMENT" "$tmp/wp/wireplumber.conf.d/50-strata-unplug-guard.conf"
fi
WIREPLUMBER_CONFIG_DIR="$tmp/wp" \
  WIREPLUMBER_DEBUG="s-linking:3,s-strata-unplug-guard:4,wp-internal-comp-loader:5,2" \
  wireplumber -p strata-test >"$tmp/wireplumber.log" 2>&1 &
wp=$!
pids="$pids $wp"
since='' within 10000 test.a default_sink

if [ "$GUARD" = broken ]; then
  # The module marks nothing of its own required that can fail: a script
  # that does not load in some WirePlumber is skipped, and sound still
  # works.
  echo "a script that does not compile is skipped, and WirePlumber runs"
  grep -q "optional component 'custom.strata-unplug-guard .*failed to load" "$tmp/wireplumber.log" ||
    fail "no notice that the script was skipped"
  kill -0 "$wp" 2>/dev/null || fail "wireplumber exited"
  pw-cat --playback --raw --format s16 --rate 48000 --channels 2 \
    --media-role Music -P '{ node.name = "test.music" }' /dev/zero >"$tmp/music.log" 2>&1 &
  pids="$pids $!"
  since='' within 10000 test.a linked_to test.music
  echo ok
  exit 0
fi

if [ "$GUARD" = 1 ]; then
  # Loaded, not just listed: an optional component nobody wants is never
  # loaded, and logs nothing about it.
  echo "the guard is loaded and WirePlumber's own pause is off"
  kill -0 "$wp" 2>/dev/null || fail "wireplumber exited"
  grep -q "loading component 'custom.strata-unplug-guard " "$tmp/wireplumber.log" ||
    fail "WirePlumber never loaded the script"
  since='' within 5000 "Value: false" sh -c "wpctl settings linking.pause-playback | head -n1"
  if grep -qiE "unplug-guard.*(error|fail)|lua.*error" "$tmp/wireplumber.log"; then
    fail "the script logged an error"
  fi
fi

pw-cat --playback --raw --format s16 --rate 48000 --channels 2 \
  --media-role Music -P '{ node.name = "test.music" }' /dev/zero >"$tmp/music.log" 2>&1 &
pids="$pids $!"
since='' within 10000 test.a linked_to test.music

echo "headphones connect: the default, and the stream follows"
add_sink test.phones 2000 901
since='' within 5000 test.phones default_sink
since='' within 5000 test.phones linked_to test.music

echo "the headphones go away"
since=$(now_ms)
remove_sink test.phones
if [ "$GUARD" = 1 ]; then
  # The hold is 3 s from the removal: unlinked for most of it, then the
  # next sink.
  holds 2000 none linked_to test.music
  within 6000 test.a linked_to test.music
  grep -q "holding rescans for 3000 ms: the default sink test.phones was removed" "$tmp/wireplumber.log" ||
    fail "the guard did not log its hold"
else
  within 1500 test.a linked_to test.music
fi

echo "a profile switch: a new sink of the same device ends the hold"
add_sink test.phones 2000 902
since='' within 5000 test.phones linked_to test.music
since=$(now_ms)
remove_sink test.phones
add_sink test.phones.hfp 2000 902
within 1500 test.phones.hfp linked_to test.music
remove_sink test.phones.hfp
since=$(now_ms)
within 6000 test.a linked_to test.music

echo "an output picked by hand: the stream follows at once"
add_sink test.phones 2000 903
since='' within 5000 test.phones linked_to test.music
since=$(now_ms)
wpctl set-default "$(node_id test.a)" 2>>"$tmp/pw-cli.log"
within 1500 test.a linked_to test.music

echo "a sink that is not the default goes away: no hold"
remove_sink test.phones
add_sink test.b 500 904
since=$(now_ms)
wpctl set-default "$(node_id test.b)" 2>>"$tmp/pw-cli.log"
within 1500 test.b linked_to test.music

# Held: the first removal, the profile switch's removal (ended by its new
# sink), and the switched sink's own removal. Not the pick by hand, nor
# the sink that was not the default.
if [ "$GUARD" = 1 ]; then
  [ "$(grep -c "holding rescans" "$tmp/wireplumber.log")" = 3 ] ||
    fail "the guard held $(grep -c "holding rescans" "$tmp/wireplumber.log") times, wanted 3"
  grep -q "hold over: a new sink of the same device: test.phones.hfp" "$tmp/wireplumber.log" ||
    fail "the profile switch did not end the hold"
fi
echo "ok"
