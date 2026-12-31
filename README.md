# Simple Voice Chat for Gourd

Players with the mod [Simple Voice Chat](https://modrinth.com/plugin/simple-voice-chat) can talk to each other on a
[Gourd](https://github.com/SoloHandCoder/gourd) server: they hear who is near, can whisper, and can make groups. Players without the
mod just play.

This is an independent plugin. It has nothing to do with the makers of the mod and contains none of their code.

## What you need

- A Gourd server.
- Every player who wants to talk: Minecraft Java Edition with the mod, version **2.6.x** or **2.7.x** (Fabric, NeoForge, ...). See
  [which versions work](#which-versions-work).
- A UDP port that players can reach. The mod's usual one is **24454**.

## Install

1. Download `simple_voice_chat.wasm` from the [release page](https://github.com/SoloHandCoder/gourd-simple-voice-chat/releases/latest) (or [build it](#build-it-yourself)) and put it into the folder `plugins` next to your server.
2. Add this to the end of `gourd.toml`. It allows the plugin to take voices from the internet:

   ```toml
   [plugins."Simple Voice Chat"]
   listen = ["udp:24454"]
   ```

3. Start the server. The log should say `Voices go over UDP 0.0.0.0:24454` (or another address).
4. If friends join over the internet: open port 24454 in your firewall and your router, and choose **UDP**. The port of the game
   is TCP, so what you did for it is not enough.
5. Join with the mod and press **V**. A small crossed-out plug at the bottom left means that there is no connection, see
   [below](#it-doesnt-work).

## First example: talk to a friend

Both join, stand next to each other, and speak. Walk apart: it gets quieter, and is gone after 48 blocks. For a group, press **V** and choose *Group*, or:

| Command | What it does |
|---|---|
| `/voicechat join <group> [password]` | joins a group |
| `/voicechat leave` | leaves it |
| `/voicechat invite <player>` | sends someone a button to join; they don't need the password, and don't see it |

Groups come in three types: in a **normal** one only members hear you, but you still hear who is near. In an **open** one, others
nearby hear you, too. In an **isolated** one you hear only the group.

For operators:

| Command | What it does |
|---|---|
| `/voicechat status` | who is connected, and how many packets came |
| `/voicechat test <player>` | measures a connection |
| `/voicechat mute <player> [minutes]` | nobody hears them, also after a restart |
| `/voicechat unmute <player>` | they may speak again |

## Which versions work

Players can have different versions of the mod and still talk to each other.

| Version of the mod | Works? |
|---|---|
| 2.7.x | yes |
| 2.6.x | yes |
| 2.5.x | only if you allow it, see below |
| older | no |

**Older versions of Minecraft** work, too: put the plugin [ViaVersion](https://github.com/SoloHandCoder/gourd-viaversion) into the
folder `plugins` as well, and do what its README says (it needs `translate = true`). Then everybody from Minecraft 1.21 on can join, and
talk. The voice chat itself needs no setting for that.
Every player takes the mod for *their* version of Minecraft:

| Minecraft | Newest mod for it | |
|---|---|---|
| 26.1 and newer, 1.21.11, 1.21.10, 1.21.8, 1.21.7, 1.21.5, 1.21.4, 1.21.1, 1.21 | 2.7.x | works |
| 1.21.9 | 2.6.x | works |
| 1.21.6, 1.21.3, 1.21.2 | 2.5.x | only if you allow it |

In December 2026 there are only test versions of 2.7.x, so most players have 2.6.x. That is fine.

**To allow 2.5.x**, set `backwards_compatibility = true` in the settings. It isn't on by itself, because that version has a weaker
encryption: nobody can simply listen in, but someone who controls the internet connection of such a player (a strange Wi-Fi, for example)
could disturb what they say, and with a lot of effort find out what they hear, also from others. If that is no problem for you and your
friends, turn it on. It changes nothing for the connections of players with a newer mod.

## Settings

The first start makes `plugins/Simple Voice Chat/config.toml`, with an explanation for every setting. Change it and run
`/plugin reload Simple Voice Chat`. The most useful ones:

| Setting | Normally | |
|---|---|---|
| `port` | `24454` | also change it in `gourd.toml` |
| `max_voice_distance` | `48` | how far voices reach, in blocks |
| `whisper_distance` | `24` | the same for whispering |
| `enable_groups` | `true` | |
| `permanent_groups` | none | groups that are always there: `[{ name = "Lobby", type = "open" }]` |
| `everyone_may_speak` | `true` | `false`: only with the permission `voicechat.speak`. The same for listening and groups |
| `backwards_compatibility` | `false` | `true`: also players with version 2.5.x of the mod, see [above](#which-versions-work) |
| `force_voice_chat` | `false` | `true`: nobody can play without the mod |
| `voice_host` | `""` | if players reach the voice port at another address than the game, for example with a tunnel |

Permissions: `voicechat.speak`, `voicechat.listen`, `voicechat.groups` (only matter if the settings above say so) and
`voicechat.admin` (the commands for operators). Operators have all of them.

## It doesn't work

- **The log says that the plugin is not allowed to take packets**: step 2 is missing, or the port is another one.
- **The log says that no voice packets of someone arrive**: UDP is blocked between them and you, see step 4. Some hosters give you
  only certain ports; use one of them as `port`.
- **"Please install version 2.6.x or 2.7.x"**: the player has an older mod, see [which versions work](#which-versions-work). The log
  says which one it is.
- **Connected, but silent**: press **V** and look at the microphone in the settings of the mod. `/voicechat status` tells whether
  someone is muted or has the sound off.

## What it can't do

- Bedrock Edition: there is no such mod.
- Add-ons of the mod for servers (recorders, radios, music discs...). They are written for other servers.
- Proxies such as Velocity are untested. The voice port has to be reachable by players directly.
- Versions of the mod before 2.5.
- What players say isn't recorded or checked. The server can't stop people from recording with other programs.

## Build it yourself

With [Rust](https://rustup.rs) and `gourd`, in this folder:

```
rustup target add wasm32-unknown-unknown
gourd build-plugin . --to path/to/your/plugins
```

## For developers

[docs/PROTOCOL.md](docs/PROTOCOL.md) describes how mod and server talk.

`cargo test` checks the parts. The tests in `server-tests` start real servers and join them with made-up players who do everything the
mod does (the first run builds the whole server and takes some minutes):

```
cd server-tests
cargo test
cargo test --release --test load -- --nocapture --ignored   # what 50 speakers cost
```

With the plugin ViaVersion they also join with every older version of Minecraft:

```
GOURD_VIAVERSION=path/to/gourd_viaversion.wasm cargo test --test minecraft -- --ignored
```

To try a server alone, let a parrot join, who repeats what it hears after a second (needs `online_mode = false`):

```
cargo run --release --example parrot 127.0.0.1:25565
```

## License

[MIT](LICENSE). Written from scratch and contains no code of the [Simple Voice Chat](https://modrinth.com/plugin/simple-voice-chat) mod. Not made or approved by its author, Mojang or Microsoft.
