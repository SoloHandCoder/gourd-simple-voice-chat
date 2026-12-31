# How Simple Voice Chat talks to a server

Notes for people who work on this plugin. They describe compatibility version **21** (mod 2.7.x), as observed from the outside:
which bytes go where, and what each side expects next. They are written from scratch; none of the mod's code or texts is here.

There are two ways between client and server:

- **Payloads** on plugin channels of the normal Minecraft connection. Slow and reliable: secrets, who is who, groups.
- **UDP packets** on a port of their own. Fast, may get lost: the voices.

Numbers are big-endian. `varint`, `string` (varint length in bytes, UTF-8) and `uuid` (16 bytes) are written as in Minecraft's own
packets. `bytes` is a varint length and that many bytes. `optional X` is a bool, and X if it is true.

## From joining to talking

```
client                                   server
  | -- request_secret (version) ----------> |  Minecraft connection
  | <---------- states, add_group... ------ |
  | <------------------------- secret ----- |  key, connection id, port, settings
  | -- client_state ----------------------> |  (muted, disabled)
  |                                         |
  | ~~ authenticate ~~~~~~~~~~~~~~~~~~~~~~> |  UDP, once per second until answered
  | <~~~~~~~~~~~ authenticate ack (nonce) ~ |
  | ~~ connection check (nonce) ~~~~~~~~~~> |  UDP, once per second until answered
  | <~~~~~~~~~~~ connection check ack ~~~~~ |
  |                                         |  now "connected"; everybody gets the new state
  | ~~ mic ~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~> |  50 per second while talking
  | <~~~~~~~~~~~ player / group / place ~~~ |
  | <~~~~~~~~~~~ keep alive ~~~~~~~~~~~~~~~ |  every `keep alive` milliseconds
  | ~~ keep alive ~~~~~~~~~~~~~~~~~~~~~~~~> |
```

- The client asks once, when it enters the world. If its version doesn't fit, the server answers with a chat message
  (`message.voicechat.incompatible_version`, with the wanted version and the name of the mod as arguments) and nothing else.
- The nonce proves that the client really receives packets at the address it sends from. Without it, somebody could make the
  server send voices to a stranger.
- **Timeout**: after ten missed keep-alives both sides give up. The client then waits; the *server* makes a new secret and sends
  it, and everything from `authenticate` on starts again. A client that gets a secret while connected drops the old connection.
- If the client leaves the game, the secret is worthless.

## Payloads

All channels begin with `voicechat:`.

| Channel | To | Content |
|---|---|---|
| `request_secret` | server | i32 compatibility version |
| `client_state` | server | bool muted, bool disabled (does not want to hear anything) |
| `create_group` | server | string name (24), optional string password (256), i16 type |
| `set_group` | server | uuid group, optional string password |
| `leave_group` | server | nothing |
| `secret` | client | see below |
| `states` | client | i32 count, then that many states; replaces all the client knows |
| `state` | client | one state |
| `remove_state` | client | uuid player |
| `add_group` | client | uuid, string name, bool has password, bool permanent, bool hidden, i16 type |
| `remove_group` | client | uuid |
| `joined_group` | client | optional uuid group (none: left), bool wrong password |
| `add_category`, `remove_category` | client | volume sliders for addons; this plugin has none |

**secret**: 16 bytes AES key, uuid connection id, i32 port, uuid player, u8 codec (0 VOIP, 1 AUDIO, 2 RESTRICTED_LOWDELAY), i32 mtu
(512 to 2048), f64 distance, i32 keep alive in ms, bool groups allowed, string voice host, bool recording allowed.
The voice host can be empty (the address of the game), `host`, `host:port` or only a port.

**state**: u8 flags, uuid player, string name, and the uuid of the group if flag 32 is set. Flags: 1 muted, 2 muted by the server,
4 disabled, 8 disabled by the server, 16 not connected, 32 in a group. There is a state for *everybody* online: players without
the mod are simply "not connected".

**group type**: 0 normal (members hear people nearby, but are heard only by the group), 1 open (they are also heard nearby),
2 isolated (they hear only the group). A group disappears with its last member, unless it is permanent.

## UDP packets

From the client: `0xFF`, uuid connection id, bytes *sealed*. From the server: `0xFF`, bytes *sealed*.

*sealed* is a 12 byte nonce and the AES-128-GCM encryption of the message with the key from `secret`; the 16 byte tag is at the end.
A nonce must never be used twice, but its content means nothing. A message is one byte for its type, then:

| Type | Name | Content |
|---|---|---|
| 1 | mic | bytes audio, i64 number, bool whispering |
| 2 | player sound | uuid channel, uuid speaker, bytes audio, i64 number, f32 distance, u8 flags (1 whispering, 2 category), [string category] |
| 3 | group sound | uuid channel, uuid speaker, bytes audio, i64 number, u8 flags (2 category), [string category] |
| 4 | sound at a place | uuid channel, uuid speaker, 3 × f64 place, bytes audio, i64 number, f32 distance, u8 flags, [string category] |
| 5 | authenticate | nothing |
| 6 | authenticate ack | 16 bytes nonce |
| 7 | ping | uuid, i64 time; the client sends it back unchanged |
| 8 | keep alive | nothing |
| 9 | connection check | 16 bytes nonce |
| 10 | connection check ack | nothing |

- **Audio** is one Opus packet of 20 ms (960 samples at 48 kHz, mono), at most 1275 bytes. No audio means "I stopped talking",
  and lets the listeners reset their decoder.
- **Number** goes up by one with every packet of the client, also over several connections. Listeners guess lost packets from gaps.
- A client plays a player sound only if it sees the speaker as an entity, from there, and only within `distance` + 1 blocks. It gets
  quieter evenly up to the distance; the server doesn't choose a curve, only the distance. Group sounds have no place.

Outside of connections there is a ping for tools: the connection id is `58bc9ae9-c7a8-45e4-a11c-efbb67199425` and the content, not
encrypted, a uuid and an i64. The answer is these 24 bytes alone.

## What an honest server has to watch

Things a changed client could do to others, if the server passed on everything:

- A **negative number** tells listeners that the audio is not Opus but raw samples. An odd length then breaks their player.
- A **jump** of the number by more than 2³¹ overflows when they count lost packets, and breaks it, too.
- Audio that is **not Opus**, or longer than 20 ms, stops the player of that voice; it starts again with the next packet, so that
  a stream of them keeps everyone's computer busy.
- The same packet sent **twice** by somebody in between: numbers in a window show it.
- Whispers sent to everyone in the normal distance could be made audible by a changed client. The same with spectators, whom
  normal players don't see and therefore don't hear.

## Older versions

| Version | Mod | For Minecraft (of those that can join) |
|---|---|---|
| 21 | 2.7.x | 1.21, 1.21.1, 1.21.4, 1.21.5, 1.21.7, 1.21.8, 1.21.10, 1.21.11, 26.1 and newer |
| 20 | 2.6.x | the same, and 1.21.9 (up to 2.6.5) |
| 18 | 2.5.x | 1.21 to 1.21.8. For 1.21.2, 1.21.3 and 1.21.6 there is nothing newer |

19 was used only while 2.6.0 was being made.

### Version 20 (mod 2.6.x)

Differences, as far as the plugin supports them:

- UDP packets begin with the uuid of the *player* instead of the connection id, and `secret` has no connection id.
- `authenticate` contains the uuid of the player and the key; its ack and the connection check are empty. So by themselves
  these packets don't show whether the address is real.
- The client sends `update_state` (bool disabled) instead of `client_state`.
- A state is: bool disabled, bool not connected, uuid, string name, optional uuid group. The flags for muting don't exist.

**How the address is proven anyway.** Both older versions send a ping back unchanged, also before they are connected. So the plugin
answers `authenticate` with a ping whose uuid is a new secret for this address. Only when the same uuid comes back from there, the ack
follows, and only then the connection check counts:

```
  | ~~ authenticate (player, key) ~~~~~~~~> |  once per second until answered
  | <~~~~~~~~~~~~~~~~~~~~ ping (secret) ~~~ |  smaller than the question
  | ~~ ping (secret) ~~~~~~~~~~~~~~~~~~~~~> |
  | <~~~~~~~~~~~~~~~~~ authenticate ack ~~~ |
  | ~~ connection check ~~~~~~~~~~~~~~~~~~> |
  | <~~~~~~~~~~~ connection check ack ~~~~~ |
```

That is as good as the nonce of version 21: whoever isn't at that address doesn't get the secret, and voices go nowhere before.

### Version 18 (mod 2.5.x)

Like version 20, and:

- *sealed* is a 16 byte random start and AES-128-CBC with PKCS#7 padding. Nothing proves that a packet wasn't changed. Somebody who can
  change packets on the way can disturb voices, and can learn from the client's reactions to many changed packets what was in one. The
  server can't do anything about that, so this version needs `backwards_compatibility = true`.
- The voice host can't be only a port. Then the port in `secret` has to be that one, and the host empty.
- `state` and `states` are called `player_state` and `player_states`. There is no `remove_state`: who leaves becomes "not connected".
