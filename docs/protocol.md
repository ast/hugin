# The Hugin protocol, version 13

How an engine (`hugind`) and its clients talk. The types are in
`crates/hugin-proto`; how they are carried is in `crates/hugin-net`. This
document says what is on the wire and what each end may rely on. Where it
and the code differ, one of them is wrong: say which and mend it.

A change to anything a peer can observe — a message, a field, a frame, a
lane — is a new version: `hugin_proto::PROTO_VERSION`. Versions are not
bridged. Engine and clients are of the same release.

## Transports

| Endpoint | Carried by | For |
|---|---|---|
| `unix:PATH` | a Unix stream socket | a client on the engine's machine |
| `quic:HOST:PORT` | QUIC (UDP), TLS 1.3 | a client on another machine |

The default port is 7373. There is no plain TCP: nothing crosses a network
unencrypted or without each end knowing the other's key.

A Unix socket is guarded by the file system (its directory is the user's
own, mode 0700, or the service's with a group) and by nothing else.

## Lanes

What an engine sends a client goes in three lanes that do not wait for
each other.

| Lane | Carries | When the client is slow |
|---|---|---|
| control | answers, state changes | never dropped; a client 256 frames behind is let go, told why, and its connection closed |
| spectrum | spectrum rows | rows are skipped, counted, and told of in one `Gap` (`missed` counts the engine's rows) before the next row that gets through |
| audio | audio packets | packets are dropped and counted; the next one sent is flagged as following a hole |

Over a **Unix socket** the three share the stream. Frames are written one
at a time, control before audio before spectrum, so a write in progress is
waited for whatever it carries.

Over **QUIC**:

- control is the bidirectional stream the client opens first;
- spectrum is a unidirectional stream the engine opens, whose first byte
  is `1`;
- audio goes as QUIC datagrams, one frame each, unreliable and unordered.
  An audio frame larger than the connection's datagram size (PCM is) goes
  on a second unidirectional stream instead, whose first byte is `2`.

A client sends only control, on its half of the control stream.

The order of frames is the engine's within a lane and undefined between
lanes: a `SubResult` may arrive after the first media of the subscription
it answers.

## Opening a connection

1. *QUIC only.* The TLS handshake, ALPN `hugin`. Each end presents a
   self-signed certificate around its Ed25519 key. What is verified is the
   handshake's signature (the peer holds the key) and, by a client that
   has met the engine before, that the key is the one remembered.
   Certificate names, dates and authorities are not looked at.
2. *QUIC only.* The client opens the control stream by writing on it.
3. Each end writes a **preamble** on the control lane and reads the
   other's: the four bytes `HUGN` and the version as a little-endian
   `u16`. Another magic or another version ends the connection; both
   numbers are in the error. *QUIC only:* the engine then opens its two
   media streams.
4. The client sends `Hello { client_name }`. A client that will not
   trust the engine's key (see "Identity and trust") closes here instead,
   without sending it.
5. The engine answers `ServerHello::Welcome` with the client's id, the
   engine's version, the state revision, a snapshot of the whole state,
   the demodulators there are, and what the client may do (`Access`). To
   a client whose key it does not let in it answers
   `ServerHello::Reject { reason }` and closes, once the client has had
   time to read it; the reason is for a person, and has the key, its
   fingerprint and the line that would let it in.

The engine gives a client five seconds for the TLS handshake, five for
the preamble and five for its `Hello`; handshakes do not wait for each
other. A client gives the engine five seconds to answer at an address,
five for the stream and preamble and five for the `Welcome`. A host name
with several addresses is tried at all of them at once, and the first to
answer is used.

## Frames

On a stream a frame is a `u32` little-endian length and that many bytes
of body, at most 1 MiB. In a datagram it is the body alone.

The body's first byte is its tag:

- `0`, **control**: a `postcard`-encoded message (`ClientMsg` from a
  client, `ServerMsg` from the engine; `Hello` and `ServerHello` first).
- `1`, **media**: a 16-byte header and a payload.

The media header, little-endian:

| Bytes | Field | |
|---|---|---|
| 4 | `sub` | the subscription the frame belongs to, as the client numbered it |
| 8 | `t` | stream time of the frame's first sample, in microseconds on the sample clock |
| 2 | `flags` | bit 0: the stream has a hole before this frame |
| 1 | `kind` | `1` spectrum, `2` audio |
| 1 | `level` | audio: the level of the signal listened to, in 0.75 dB steps below full scale (`255` is 0 dBFS); `0` for none told |

A spectrum payload is a `SpectrumFrame`. An audio payload is 20 ms of
48 kHz mono: 16-bit little-endian PCM, or one Opus packet. The first frame
of an audio subscription has the hole flag set.

## Messages

From a client (`ClientMsg`):

| Message | Answered by |
|---|---|
| `Cmd { req, cmd }` | `CmdResult { req, result }`, and a `State` to everyone if it changed anything |
| `Subscribe { sub, spec }`, `UpdateSub { sub, spec }` | `SubResult { sub, result }`; then media with that `sub` |
| `Unsubscribe { sub }` | nothing |
| `Ping(u64)` | `Pong` with the same number, from the connection's own task |
| `Stats { req }` | `Stats { req, stats }`, from the controller |

Every `Cmd` and `Stats` is answered, in the order asked. The engine reads
no more of a client's messages while 64 of them wait for the controller's
answer, so a client that asks without reading is held back by the
transport, never answered in part.

From the engine (`ServerMsg`): `CmdResult`, `State { rev, origin, change }`,
`SubResult`, `Gap { sub, missed }`, `Stats`, `Pong`, and `Plugin { sub,
event }` (reserved for decoders).

A `Command` is an absolute set (`SetCenter(f64)`, never "up by"): open,
close, start and stop the receiver, its centre, rate and settings, the
spectrum's configuration, create and remove channels and their frequency,
demodulator and settings, and the receiver's location. The list is
`command.rs`.

State is the engine's alone. Every change is broadcast to every client as
`State` with a revision that grows by one, and `origin` names the client
whose command caused it. A client that has fallen 1024 changes behind is
disconnected: changes cannot be skipped, and a new connection begins from
a fresh snapshot.

A client may hold 32 subscriptions. A spectrum subscription names a
frequency range, a number of bins and which of max, average and min it
wants; an audio subscription names a channel and a codec.

## Standby

The engine makes nothing that nobody takes. A spectrum row is worked out
only while some client holds a spectrum subscription, and a channel
demodulates only while some client holds a subscription to its audio; the
first audio frame a listener gets has the hole flag set.

A receiver that has been started says which of three things it does
(`DeviceState.stream`, a `StreamStatus`): `Stopped`, `Streaming`, or
`Standby`. One that streams with no subscription held by anybody, for as
long as the engine was told to allow (`hugind --standby SECONDS`, 30 by
default, `never` for not at all), is put in standby: its stream ends, its
channels are `Idle`, and everybody is told by a `State`. Being connected
is not use; holding a subscription is. Any subscription to the spectrum
or to a channel's audio starts it again, told likewise, and what was
subscribed to then comes. If it does not start, it is `Stopped`.
`StopStream` ends standby too, and `StartStream` always starts the
receiver, whoever is there.

A client therefore treats `Standby` as started: it subscribes, and does
not ask for `StartStream`.

## Identity and trust

Every engine and every client has an Ed25519 key, made the first time it
is needed and kept in a file readable by its owner alone:
`~/.local/state/hugin/identity.key`, or `$STATE_DIRECTORY/identity.key`
for an engine run as a service. A key is written `ed25519 BASE64`; its
fingerprint is `SHA256:` and the unpadded base64 of the SHA-256 of its 32
bytes.

A client keeps the key of each engine it has met in
`~/.config/hugin/known_engines`, one `ENGINE ed25519 BASE64` per line.
`ENGINE` is `HOST:PORT` as the user gave it for an engine asked for by
address, and `name:NAME` (lower case, spaces as they are) for one asked
for by the name it announces: a name is looked up on the network anew
each time and may be answered by anyone, so it is the name the key is
tied to, wherever the engine is. An engine met for the first time is
not trusted unasked: the client ends the connection before its `Hello`
and shows the user the fingerprint, to compare with the one the engine
gives of itself; only when the user says so is the key remembered
(`hugin-ctl --accept-new`, the question `hugin-gtk` asks). One that
shows another key than the one remembered is refused, and the user is
told both fingerprints and the file to mend if the new key is right.

An engine lets in over QUIC the keys in its file of authorised keys
(`hugind --authorized-keys`, by default `~/.config/hugin/authorized_keys`),
one `ed25519 BASE64 NAME` per line; `#` begins a comment. `NAME` is one
word, for the reader and the log. A fourth word `listen` gives
`Access::Listen` in place of `Access::Control`: such a client may
subscribe, ping and ask for statistics, and each of its commands is
answered `CmdResult` with an error and carried out not at all. The last
line for a key counts. The file is read anew for every client that
comes; one that cannot be used then (unreadable, a line that is wrong,
a last line not ended, as in a file half written) changes nothing until
it is right. A
change is for those who connect after it: a connection already made
lasts until it ends. A missing file lets in nobody; an engine without a
home directory must be told the file. `hugind
--allow-anyone` lets in every key with `Access::Control`, for a network
that is one's own.

The Unix socket has no keys: whoever may open it has `Access::Control`.

An engine may announce itself by mDNS as `_hugin._udp.local.` with the TXT
records `proto` (this version), `version` (the release) and `fp` (its
key's fingerprint). What is announced is a hint for finding the engine and
for a person to compare; only the key seen in the handshake is trusted.

## Staying alive, and ending

*QUIC.* Each end sends a keep-alive every two seconds and takes the other
for gone after eight seconds of silence. An engine that shuts down closes
its connections with the reason as text, so that clients know at once; one
that vanishes is noticed by the silence. Either way the client is told
why in words.

*Unix.* The socket's own end is the end.

A client that means to stay connects again: after half a second, then
twice as long each time up to ten seconds, each wait off by up to a fifth
either way. An engine asked for by name is looked up again at every
attempt. Subscriptions do not outlive a connection: the client takes the
new snapshot and asks for its streams anew. It stops trying only where
trying cannot help: another protocol version (shown or announced),
another key than remembered, an engine not met before that the user
has not said to trust, a `Reject`, a name that two engines
announce, a key file or `known_engines` of its own that cannot be
understood, or no home directory to keep them in.

## Audio over a lossy link

Datagrams are lost and reordered. A client places each audio
frame by its `t`: the next one in time is played; where one or a few are
missing the decoder fills their 20 ms from what went before; a frame whose
place is past is not played; a hole of more than five frames, or a frame
with the hole flag, begins the stream anew, with nothing put in between.
Short of that, what is played is as long as the time it covers.

The engine's Opus encoder is told to expect a tenth of its packets lost.
A client keeps 120 ms of audio in hand before the sound card, and more —
up to 400 ms — the more unevenly frames arrive, measured as RTP measures
jitter.

## Numbers

| | |
|---|---|
| Default port | 7373/udp |
| Largest frame | 1 MiB |
| Handshake steps | 5 s each |
| Keep-alive, idle timeout | 2 s, 8 s |
| Control, spectrum, audio lanes | 256, 4, 10 frames |
| Subscriptions per client | 32 |
| Questions awaiting the controller, per client | 64 |
| State changes a client may be behind | 1024 |
| Audio frame | 20 ms, 48 kHz mono |
| Reconnect waits | 0.5 s doubling to 10 s, ±20 % |
