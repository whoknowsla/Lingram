# Media and calls

This page describes how Lingram plays, records and routes sound and video:
the application-wide audio devices, the media players and their fallbacks,
voice messages, one-to-one calls, video chats and screen sharing. Each rule
names the code that implements it.

## Audio devices

### One microphone and one speaker for everything

The microphone and speaker a user picks are a choice for the whole
application, not a call setting (`crates/tg-gtk/src/audio.rs`, module
comment). A voice message that plays on the laptop speakers while the call it
answers went to a headset is a bug. Every audio path resolves the same
choice:

- calls, through NTgCalls' own device list (`crates/tg-gtk/src/call_native.rs`);
- voice-message playback, recording and the sound cues, which build their
  GStreamer sink or source element from the chosen device
  (`crates/tg-gtk/src/voice.rs`, `crates/tg-gtk/src/sounds.rs`);
- libmpv music and video, through its `audio-device` option
  (`Audio::mpv_output`, which gives `pulse/<id>` or `alsa/<id>`);
- the GStreamer video fallback, which has no device API at all (see
  [streams Lingram does not open itself](#streams-lingram-does-not-open-itself)).

The choice is made in Settings, on the Audio page
(`crates/tg-gtk/src/settings/audio.rs`), and changes take effect at once.

### How devices are found

`start_monitor` runs a GStreamer `DeviceMonitor` for audio sources and sinks
for the life of the application, and reloads the list when devices come and
go, after letting the list settle for half a second so a card switching
profile costs one reload (`crates/tg-gtk/src/audio.rs`).

- It calls `set_show_all_devices(true)`. Without it the monitor reports only
  PipeWire's view, because PipeWire's provider hides PulseAudio's and ALSA's,
  and PipeWire identifies a device by an object serial that changes on every
  boot, so a stored choice would not survive a restart.
- `preferred_backend` then keeps PulseAudio's devices when there are any, and
  ALSA's only on a machine with no sound server. PipeWire's own provider is
  skipped. Duplicates of the same identifier are dropped before sorting by
  name.
- A device is kept only if its element names its device in a `device`
  property; that string is the shared identifier.
- Monitor sources (identifiers ending in `.monitor`) are left out of the
  microphone list: they capture what is already playing.

### What is stored

The choice is a `DevicePreference` in `settings.json`: the platform's own
identifier and the display name (`crates/tg-core/src/settings.rs`). The
identifier is a PulseAudio node name or, without a sound server, an ALSA PCM
such as `hw:1,0`; a camera is a V4L2 path. That is the one name GStreamer,
`pactl` and NTgCalls all agree on. An empty identifier means "follow the
system default".

Older settings files stored NTgCalls' opaque JSON descriptor instead; the
deserialiser extracts the identifier from it (`{"id": …}`, or the two-item
array NTgCalls was seen to use for Linux cameras), so upgrading does not reset
a user's devices (`id_from_legacy_metadata`).

### Unplugged devices

A device that disappears keeps its place as the user's choice. Settings lists
it as `settings-device-not-connected` ("{ $device }, not connected",
`crates/tg-i18n/locales/en/settings.ftl`), and playback and recording use the
system default until it returns (`Audio::element`, which logs that the
preferred device is not present and returns no element). The choice is never
replaced by "System default" on the user's behalf.

### Streams Lingram does not open itself

The GStreamer video fallback plays through `GtkMediaFile`, whose pipeline is
private to GTK: there is no property, signal or environment variable to pick
its output device, and libpulse does not read `PULSE_SINK`. So
`Audio::route_foreign_streams` lists this process's sound streams with
`pactl -f json list sink-inputs` before the stream opens, and afterwards
moves only the new ones to the chosen speaker with
`pactl move-sink-input`, retrying a few times while GTK creates the stream
(`crates/tg-gtk/src/audio.rs`).

Only streams GStreamer opened **in this process** are touched: a stream must
have this process's `application.process.id` and Lingram's client name
(`gstreamer_stream_indexes`). Other applications' audio, Orca's speech
included, is never moved. When the user follows the system default, or no
PulseAudio-compatible server answers, nothing is moved at all.

### Devices during a call

Both call coordinators listen for device changes (`follow_audio_devices` in
`crates/tg-gtk/src/calls.rs` and `crates/tg-gtk/src/group_calls.rs`). On a
change they first call `NativeLibrary::refresh_devices`, because NTgCalls
enumerated its devices when it loaded and does not know about one plugged in
since, and then push the resolved devices into the running call. This
follows Telegram Desktop (`Call::setupMediaDevices` in `calls_call.cpp`).
The device a call follows is the one Settings names now, read again on each
change, not the one it had when the call started.
The device menus in a call window change only the current call, and a device
chosen there holds against Settings for the rest of that call
(`microphone_chosen_here`, `speaker_chosen_here` on both coordinators'
`ActiveCall`). After every device change, moved or not, both coordinators
hand the window's menus the device list and the preferences again
(`DeviceChoice::show` in `crates/tg-gtk/src/calls.rs`): the button's name is
the answer to which device the call follows, so it must not go on naming the
old one, and a device plugged in mid-call must be offered. A chosen device
that is not connected keeps its name with "not connected" and checks no
item, as Settings does.

## Media players

Music and video prefer libmpv, rendered inside the window, with GStreamer as
the fallback in the same window. Voice messages, device monitoring and sound
cues always use GStreamer. All players share Lingram's own controls; the
keys are decided by `tg_core::playback::playback_command`
(`crates/tg-core/src/playback.rs`).

### libmpv, loaded at run time

`crates/tg-gtk/src/mpv.rs` loads libmpv's stable C client API through a small
function table resolved with `dlopen`, so Lingram has no link dependency on
it and starts without it. The candidates, in order: `LINGRAM_MPV_LIB` if set,
then `libmpv.so.2`, then `libmpv.so`. Only client API 2.x is accepted
(`compatible_api_version`). Video renders into a GTK OpenGL area through
libmpv's render API, with GL entry points resolved through libepoxy; libmpv's
render callback only sets an atomic flag, and every draw happens on the GTK
main thread.

Each player is configured so that a received file can never make libmpv
reach the network or run anything (`Player::new`): `config`, `terminal`,
`input-default-bindings`, `osc`, `load-scripts` and `ytdl` are off,
`access-references` and `load-unsafe-playlists` are `no`, and FFmpeg is
limited to the `file`, `crypto` and `data` protocols. A file that redirects
to other media ends with an error instead of being followed.

### LC_NUMERIC before every mpv_create

libmpv refuses to create a player unless `LC_NUMERIC` is `C`.
`force_c_numeric_locale` sets it immediately before **every** `mpv_create`,
not once at load time, because the locale is process-wide and
`gtk::init`, which runs after libmpv may first have been bound, sets it back
to the user's locale. A one-time fix there silently sent every video to the
GStreamer fallback for the rest of the session. The function first reads the
current value and writes only when it is not already `C`; the write is a
known, documented race with other threads' `setlocale` reads, accepted
because the alternative is no libmpv at all.

### Falling back to GStreamer

When libmpv cannot create a player, the same window uses GStreamer instead,
and that is announced once per process (`announce_mpv_fallback_once` in
`crates/tg-gtk/src/media.rs`, `media-mpv-unavailable`). When libmpv starts
but fails on a particular file, the player says it is trying GStreamer and
switches in place (`fallback_from_mpv`, `media-mpv-video-failed` and
`media-mpv-audio-failed`). The video fallback uses `gtk::MediaFile`.

Because `GtkMediaFile` hides its bus, the file is first probed with
GStreamer's `Discoverer` (`probe_gstreamer`). A `MissingPlugins` result is
reported from its structured answer as "a required decoder" or a count of
them (`media-missing-decoders`); the installer details are deliberately not
read aloud, and backend error text is never pattern-matched. When neither
backend can play the file, the player says why at `Urgent` and hands the file
to the system's media player (`PlayerCore::final_failure`), through the same
risky-file policy as any other file opened outside Lingram (see
[untrusted input](security.md#untrusted-input)). Every player also has an
**Open in your media player** button.

### Timers belong to the player's own main context

Player timers use `attach_tick`, which attaches to the thread-default main
context rather than with `glib::timeout_add_local` on the process default
context (`crates/tg-gtk/src/mpv.rs`). A source left on the default context
can outlive the player and run on the wrong thread, which matters for the
display tests (see [testing](testing.md#ignored-diagnostics-and-process-globals)).

## Voice messages

`crates/tg-gtk/src/voice.rs` plays and records voice messages on GStreamer
directly. `gtk::MediaFile` is not used because it has no playback rate, and
slowing a voice message down or speeding it up is the feature listeners ask
for most.

### Playback

- One voice message plays at a time; starting another stops the first.
- The pipeline is `playbin`, not `playbin3`: in GStreamer 1.28.4 `playbin3`
  could abort the whole process when a cue and a voice message overlapped
  (`build_stable_playbin`). Sound cues use the same stable pipeline.
- A `scaletempo` filter is set as the audio filter and made compulsory with
  the `force-filters` flag, so a faster message is not also higher-pitched.
  Its tuning properties are set only if this GStreamer build has them, since
  a panic on the key press that plays a message would abort the client. Video
  goes to a `fakesink`.
- A rate change is a flushing seek.
- The pipeline's bus is watched with `Bus::add_watch_local`, and the returned
  `BusWatchGuard` is kept for the life of the player: dropping the guard
  removes the watch.

### Network demuxers are refused

When GStreamer is first initialised, the demuxers that turn a file into
network requests (`hlsdemux`, `hlsdemux2`, `dashdemux`, `dashdemux2`,
`mssdemux`, `mssdemux2`, `sdpdemux`) are given rank `NONE`, which autoplugging
skips (`refuse_network_demuxers`). The registry is process-wide, so this also
covers the pipeline GTK keeps to itself.

### Recording

`Recorder::start` builds source, `level`, `opusenc`, `oggmux` and `filesink`:
the chosen microphone as an element property, or `autoaudiosrc` when the
user follows the system default. The `level` messages, 20 a second, give the
peaks for Telegram's 5-bit waveform (`crates/tg-core/src/waveform.rs`).

- The recordings directory is made owner-only before anything is written,
  because `filesink` creates files with the umask's mode; the finished file
  is narrowed to `0600` with `private_files::restrict`.
- `finish` drops the bus watch **before** sending end-of-stream and waiting
  for it. A bus is either watched or polled, and a watch would swallow the
  end-of-stream message the wait needs. Only an acknowledged end-of-stream
  counts as a recording; otherwise the Ogg stream was never closed, and the
  file is discarded rather than sent.
- The duration sent is the audio the encoder received, summed from the
  `level` messages, not wall-clock time.
- A recorder dropped without `finish` stops its pipeline and deletes its
  file (`Drop for Recorder`), so the microphone is never left open.

## One-to-one calls

TDLib carries call state and signalling; NTgCalls, a native library loaded at
run time, carries the WebRTC media.

### Signalling in tg-core

The requests are in `crates/tg-core/src/session/calls.rs`: `createCall`,
`acceptCall`, `sendCallSignalingData` and `discardCall`. Updates follow the
usual flow (`crates/tg-core/src/reducer.rs`):

- `updateCall` is written to the store with `upsert_call` before
  `CallUpdated` is published.
- `updateNewCallSignalingData` is appended to the call's bounded queue in the
  store (at most 256 packets) with a sequence number taken under the queue's
  lock (`StoreWriter::push_call_signal`), and only then is
  `CallSignalingData` published.

`CallSignalingData` is coalesced per subscriber, so the call coordinator
reads every packet after the last sequence it handled with
`Store::call_signals_after`, rather than one packet per event
(`crates/tg-gtk/src/calls.rs`).

### Connecting the call

`connect` in `crates/tg-gtk/src/call_native.rs` hands `ntg_connect_p2p` what
`callStateReady` carries:

- The servers. A field a server does not have (a WebRTC server's peer tag, a
  reflector's user name and password) is passed as null, because NTgCalls
  treats any server with a peer tag, even an empty one, as a Telegram
  reflector.
- The library versions both sides support. NTgCalls 3.0.6 offers 8.0.0,
  9.0.0, 12.0.0 and 13.0.0 and picks the highest the other side shares, so a
  call with a current client runs the newer signalling.
- `custom_parameters`, the server's JSON tuning for this call (which
  reflectors to use, whether to skip the first ping). It is passed only when
  it is a JSON object, and nothing is passed otherwise
  (`engine_custom_parameters`): NTgCalls parses it with no fallback and
  later looks keys up on its own network threads, where a value that is not
  an object throws with nothing to catch it. Without it the engine uses its
  defaults. The text is never logged.

### Loading NTgCalls

`library_candidates` in `crates/tg-gtk/src/call_native.rs` tries, in order:

1. `LINGRAM_NTGCALLS_LIB`, if set;
2. in debug builds only, `third_party/ntgcalls/lib/libntgcalls.so` in the
   workspace the binary was built from (a release binary must not carry the
   build machine's path);
3. `libntgcalls.so` by bare name, which the dynamic loader resolves through
   the binary's `$ORIGIN` RUNPATH and the system's paths;
4. `/usr/local/lib/libntgcalls.so`;
5. `/usr/lib/libntgcalls.so`.

If none loads, calls are unavailable and the reason names the library, the
setup script and the variable (`call-native-library-missing` in
`crates/tg-i18n/locales/en/calls.ftl`). Settings > Calls shows the loaded
engine's version (`settings-calls-engine`) when the library reports one.

The binding is written against the C header of NTgCalls 3.0.6, the version
`scripts/setup-ntgcalls.sh` installs. NTgCalls 2 exports many of the same
function names with other signatures, so a library that lacks
`ntg_instance_create` but has the old `ntg_init` is refused as version 2
(`call-native-library-version-2`) rather than half-resolved, and one whose
`ntg_get_version` reports another major version is refused as well
(`call-native-library-version`). Either reason reaches the user inside
`call-native-library-missing`. Every struct that crosses the boundary is
pinned field by field against that header
(`ntgcalls_ffi_layouts_match_the_pinned_c_header`), and so is every enum
value the binding sends or matches
(`ntgcalls_enum_values_match_the_pinned_c_header`).

Everything the library hands over is `malloc`ed, and is released only with
the library's own typed frees: `ntg_string_free` for the join and
presentation payloads, `ntg_media_devices_free` for the device lists and
`ntg_protocol_free` for the protocol. `ntg_get_version` and `ntg_last_error`
return text the library keeps, which is copied and never freed.

Symbols the binding can do without are resolved with `optional_symbol`:
`ntg_get_state`, `ntg_get_version`, `ntg_on_stream_end_callback`,
`ntg_init_presentation` and `ntg_stop_presentation`. A library without them
still makes calls; it only loses the feature (state read-back, version
display, word of a screen capture that ended, screen sharing).

### The engine worker and its callbacks

Each engine runs every native command on a dedicated worker thread.
NTgCalls 3's functions block until their work is done and answer with an
`ntg_result`; `check` turns a failure into the engine's own words, read from
`ntg_last_error` on the same thread straight after the call. Every callback
is registered before the call is created, because the instance reads them
without a lock from its own threads.

NTgCalls calls back from its own threads; each callback copies its payload,
sends it over a channel and never touches GTK, and its body runs inside
`ffi::guard`, so a panic is logged and the event dropped instead of
unwinding into C (`crates/tg-gtk/src/ffi.rs`). The call coordinator drains
the channel from a GTK timer (`poll_native`). A connection-state change
names its connection, and only the call's own
(`NTG_CONNECTION_KIND_NORMAL`) becomes `NativeEvent::Connection`: a screen
share's second connection closing is what stopping the share does, not the
call ending. Failing and timing out both end a call.

Dropping an engine sends it `Stop` and waits for the worker, for at most
`WORKER_EXIT_TIMEOUT` (5 s). A worker that does not finish in that time is
left running, and the user is told urgently that the call engine stopped
responding (`call-native-unresponsive`; invariant 156).

### Which device goes in which audio slot

NTgCalls' media description has a microphone slot and a speaker slot, but
they name streams, not hardware. When playing back, the microphone slot is
the **other person's** audio, and the device in it is where that audio is
rendered. NTgCalls decides whether to receive audio at all from that slot,
so putting the speaker in the speaker slot, as the names suggest, negotiates
a call in which you cannot hear the other person and nothing reports an
error. `audio_device_for` makes the choice: the speaker for the playback
mode, the microphone for capture. It is unit-tested, and it is the only
place that decides this.

### The engine's read-back decides the outcome

The microphone and camera are states the user cannot perceive, so believing
a call is muted while it is still transmitting is the failure to prevent.
`apply_media_control` in `crates/tg-gtk/src/call_native.rs` runs a control
and then asks the engine what it is actually doing (`ntg_get_state`):

- Success or failure is decided by the read-back, not by the return code: a
  request reported as successful can leave the microphone live, and a
  refused one may have taken effect anyway.
- `NativeEvent::MediaApplied` carries the engine's state, and only for the
  fields the request named, so a mute can never change the camera's label.
- A request that did not take effect, or whose return code failed, also
  produces `NativeEvent::ControlFailed`. A device change reports a refused
  return code even when the read-back looks right, because the read-back
  does not describe the microphone or speaker.
- Only when the engine cannot be asked (no `ntg_get_state`) does the return
  code decide, and on failure no state is invented.

Labels, announcements and server writes for mute and camera wait for
`MediaApplied`; nothing is shown optimistically
(`crates/tg-gtk/src/calls.rs`, `NativeEvent::MediaApplied`).

### Failures do not end the call

A mid-call control that fails is reported, and the call goes on. This is
tgcalls' rule: its mid-call controls discard the engine's error, and only
the connection state ends a call. In `crates/tg-gtk/src/calls.rs` only
`NativeEvent::Connection(ConnectionState::Failed)` ends the call, and a
`Closed` connection only updates the status.

The other person muting or turning off their camera arrives as
`NativeEvent::RemoteMedia`, from NTgCalls' remote-source callback.

## Video chats

A video chat is a group call bound to a chat: the chat names it in
`chat.video_chat`, and the call itself arrives as `groupCall` and
`groupCallParticipant` objects. The reducer stores them and also publishes
`ChatUpdated` for the owning chat, so headers and rows refresh the way they
always do (`crates/tg-core/src/reducer.rs`, `updateGroupCall`). An ended call
keeps no participants. The decisions are pure functions in
`crates/tg-core/src/group_call.rs`.

### The entry point

`group_call::entry` decides what a chat's video-chat control offers, as a
`VideoChatEntry`: `None` (no control at all), `Start` (for someone who may
manage video chats), `Join`, `Scheduled`, or `Return` to a call this user is
in. A call TDLib has ended counts as no call. `need_rejoin` means TDLib no
longer holds the join, so the entry is `Join` even while `is_joined` is still
true.

### Mute rules

- `self_mute_state` says what the user's own mute button means: unmuted,
  muted by choice, or muted by an administrator, in which case pressing it
  raises a hand instead of unmuting, because TDLib would refuse the unmute.
- The administrator condition is
  `is_muted_for_all_users && !can_unmute_self`, written once in
  `silenced_by_admin`.
- `must_force_mute` applies that condition to this user's own record. An
  administrator's mute only changes server state, so the client must force
  its own microphone shut or it keeps transmitting; the group coordinator
  sends the mute to the engine and re-sends it if the engine reports a live
  microphone (`crates/tg-gtk/src/group_calls.rs`).
- The user's own mute goes to the server once the engine has carried it out.
  One made before this account's participant reaches the store, in the
  first moments after joining, is owed rather than dropped
  (`server_mute_unsent`) and sent by `apply_participants` when the
  participant arrives, if the server holds something else.

### Joining is a payload exchange

Joining a video chat is not signalling but an exchange of descriptions
(`crates/tg-gtk/src/call_native.rs`, the group engine worker):

1. The engine creates the call and produces an offer (`create_group_call`).
   The audio source identifier TDLib needs is the `ssrc` in that offer's JSON
   (`join_payload_source`).
2. Capture and playback sources are attached, and the microphone is muted
   first if the user joins muted.
3. The offer goes to the interface as `NativeEvent::JoinPayload`, and from
   there to TDLib as `joinVideoChat` with `groupCallJoinParameters`
   (`crates/tg-core/src/session/calls.rs`).
4. TDLib's answer goes back to the engine as `GroupCommand::Connect`, which
   calls `ntg_connect`.

Join answers are bound to a join generation, so an answer that lands after
the user left, or left and rejoined the same chat, is not given to an engine
that no longer exists (`join_generation` in `crates/tg-gtk/src/group_calls.rs`).

A call whose media fails after the join was accepted (`fail`: the connection
failed, the engine reported an error, or a rejoin could not start) is left on
the server too, with `leaveGroupCall`, as **Leave** does. Otherwise the
server and TDLib go on counting this account as joined: the room lists the
user, and the chat's header offers to return to a call they are not in.

Incoming video is deliberately not rendered.

## Screen sharing

Sharing the user's own screen in a video chat is the one visual feature
Lingram implements, because its direction is outward: a sighted person on the
other end can see what the user cannot describe
(`crates/tg-core/src/group_call.rs`, `ScreenShareEntry`).

### When it is offered

`screen_sharing_support` (`crates/tg-gtk/src/call_native.rs`) refuses up front,
so the control is absent rather than failing when pressed:

- under Wayland (`WAYLAND_DISPLAY` set), where x11grab would capture almost
  nothing;
- without an X11 `DISPLAY`;
- without `ffmpeg` on the `PATH`.

In a call, `group_call::screen_share_entry` returns `ScreenShareEntry::Start`
only once the call's own RTC connection is up, the user is joined and not in
need of a rejoin, the server allows video in the call, and the user is not
silenced by an administrator. A share already running always gets
`ScreenShareEntry::Stop`, whatever the server has decided since. The engine
must also be able to share (`GroupEngine::can_share_screen`). The share-screen shortcut runs the
same decision again rather than relying on the button being hidden
(`toggle_screen_share` in `crates/tg-gtk/src/group_calls.rs`).

### How the screen is captured

The capture is NTgCalls' shell source (`NTG_MEDIA_SOURCE_SHELL`): a command
whose standard output is raw YUV 4:2:0 frames, here
`ffmpeg -v error -f x11grab -framerate 30 -i '<DISPLAY>' -an -f rawvideo -pix_fmt yuv420p -vf scale=1280:720,fps=30 pipe:1`
(`screen_capture_command`), with `DISPLAY` single-quoted because the string
reaches `/bin/sh -c`. The desktop source (`NTG_MEDIA_SOURCE_DESKTOP`) is not
an option: on an X11 session the pinned NTgCalls build refuses it with
`-404: Unsupported platform for desktop capture` and enumerates no screens,
because libwebrtc creates its desktop capturer only for a Wayland session
with PipeWire.

The shell source is the engine's primary video path, the one tgcalls builds
its own video sources on.

### Starting a share

A screen share is a second connection onto the call:

1. The engine produces a presentation offer with `ntg_init_presentation`,
   which refuses before the call's RTC connection exists.
2. The offer goes to TDLib as `startGroupCallScreenSharing`.
3. The answer goes back to the engine (`connect_presentation`), and the screen
   is added to the capture description.
4. The presentation's own connection comes up. NTgCalls opens the capture
   only then, so only then does the engine send `PresentationStarted`; a
   connection that fails, or is still connecting after NTgCalls' ten-second
   timeout, ends the share as a lost connection instead.

The answer is bound to `share_generation` as well as to the call identifier,
because leaving and rejoining the same chat keeps the identifier but replaces
the engine and its source. An answer for an attempt that is over is not
connected; instead the server-side share is ended and the presentation
connection the attempt opened is closed (`start_screen_sharing` and
`share_attempt_over` in `crates/tg-gtk/src/group_calls.rs`). Nothing on
screen claims a share before the engine confirms it.

### Stopping a share

- The state is cleared on the way out, not after the engine answers, so a
  failed stop can never strand the screen with no way to stop it.
- The two halves of a stop are independent: the screen is taken out of the
  capture description even when `ntg_stop_presentation` refuses, so the
  ffmpeg capturer is not left running (`stop_sharing`).
- What is said waits for the engine. `ntg_media_state.presentation_stopped`
  is read back after the stop, and only when it confirms that no screen
  capture feeds the call is the stop announced, at `Urgent`
  (`NativeEvent::PresentationStopped`). Without a read-back, the return codes
  decide.
- If a stop is not confirmed, the user is told plainly that the screen could
  still be shared and that leaving the call is certain
  (`chats-call-control-stop-share-failed` in
  `crates/tg-i18n/locales/en/summary-chats.ftl`).

### A share that ends by itself

- The capture command can exit (ffmpeg dies, the display goes away), which
  NTgCalls reports through its stream-end callback, and the presentation's
  own connection can fail or time out. Both reach the group worker as
  `GroupCommand::PresentationEnded`, through its command queue, so they are
  handled in order with what the user asked for.
- The worker ignores the notice for a share that is already over. For a
  capture's end it also checks the read-back, because the notice can arrive
  late for an earlier capture; a capture still in the description means the
  share in use is fine. Otherwise it takes the share down as a stop does.
- The coordinator then clears the share, ends it on the server and says why
  at `Urgent`: `chats-screen-share-capture-ended` or
  `chats-screen-share-connection-lost` (`screen_share_stopped` in
  `crates/tg-gtk/src/group_calls.rs`). A share the user had already stopped
  is answered by its own stop instead.
- A share still waiting for its own connection (step 4 above) ends the same
  way, but was never said to have started, so it is said not to have
  started (`chats-call-control-share-failed`) and the button offers a new
  share again (`ActiveCall::share_ended_by_engine`). When the engine cannot
  confirm that stop either, the share is still no longer pending
  (`ActiveCall::stop_refused`); left pending, every later press would answer
  that a share is already starting.
- A presentation connection that closes is not a cause, since closing it is
  what stopping a share does.
