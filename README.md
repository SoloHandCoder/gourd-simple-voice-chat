<p align="center"><img src="docs/images/gourd.svg" width="96" height="96" alt="The Gourd logo: an orange bottle gourd"></p>

<h1 align="center">Simple Voice Chat for Gourd</h1>

<p align="center">Players with the mod <a href="https://modrinth.com/plugin/simple-voice-chat">Simple Voice Chat</a> can talk to each other on a <a href="https://github.com/SoloHandCoder/gourd">Gourd</a> server.<br>They hear who is near, can whisper, and can make groups. Players without the mod just play.</p>

<p align="center">
  <a href="https://github.com/SoloHandCoder/gourd-simple-voice-chat/releases/latest"><img src="https://img.shields.io/github/v/release/SoloHandCoder/gourd-simple-voice-chat?label=version&color=d2691e" alt="Newest version"></a>
  <img src="https://img.shields.io/badge/Minecraft-26.4.1-3f7d2c" alt="Minecraft 26.4.1">
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-555555" alt="License: MIT"></a>
</p>

<p align="center"><a href="https://github.com/SoloHandCoder/gourd-simple-voice-chat/releases/latest"><b>Download</b></a> · <a href="#install">Install</a> · <a href="#which-versions-work">Which versions work</a> · <a href="#it-doesnt-work">It doesn't work</a></p>

![A player in Minecraft with a loudspeaker next to the name, because they are talking](docs/images/talking.png)

<p align="center"><sub>A loudspeaker next to the name shows who is talking. The microphone at the bottom left is you.</sub></p>

This is an independent plugin. It has nothing to do with the makers of the mod and contains none of their code.

## What you need

- A Gourd server.
- Every player who wants to talk: Minecraft Java Edition with the mod, version **2.6.x** or **2.7.x** (Fabric, NeoForge, ...). See [which versions work](#which-versions-work).
- A UDP port that players can reach. The mod's usual one is **24454**.

## Install

**With the launcher** (Gourd 0.2.0 or newer): open **Plugins**, then **Discover plugins**, and click **Install** next to Simple Voice Chat. Then go on with [friends over the internet](#friends-over-the-internet).

**By hand:**

1. Download `simple_voice_chat.wasm` from the [release page](https://github.com/SoloHandCoder/gourd-simple-voice-chat/releases/latest) and put it into the folder `plugins` next to your server.
2. Add this to the end of `gourd.toml`. It allows the plugin to take voices from the internet:

   ```toml
   [plugins."Simple Voice Chat"]
   listen = ["udp:24454"]
   ```

3. Start the server. The log should say `Voices go over UDP 0.0.0.0:24454` (or another address).

### Friends over the internet

Open port **24454** in your firewall and your router, and choose **UDP**. The port of the game is TCP, so what you did for it is not enough.

## Talk to a friend

Both join with the mod, stand next to each other, and speak. Walk apart: it gets quieter, and is gone after 48 blocks.

Press **V** for the menu of the mod. A small crossed-out plug at the bottom left means that there is no connection, see [below](#it-doesnt-work).

<p align="center"><img src="docs/images/menu.png" width="480" alt="The menu of the mod, with the buttons Settings and Group"></p>

**For a group**, press **V** and choose *Group*, or use a command:

| Command | What it does |
|---|---|
| `/voicechat join <group> [password]` | joins a group |
| `/voicechat leave` | leaves it |
| `/voicechat invite <player>` | sends someone a button to join; they don't need the password, and don't see it |

| Type of group | Who hears whom |
|---|---|
| normal | only members hear you, but you still hear who is near |
| open | others nearby hear you, too |
| isolated | you hear only the group |

**For operators:**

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
| 2.5.x | only if you [allow it](#allow-25x) |
| older | no |

In December 2026 there are only test versions of 2.7.x, so most players have 2.6.x. That is fine.

### Older versions of Minecraft

Install the plugin [ViaVersion](https://github.com/SoloHandCoder/gourd-viaversion) as well. By hand, it needs `translate = true` in `gourd.toml`, as its README says. Then everybody from Minecraft 1.21 on can join, and talk. The voice chat itself needs no setting for that.

Every player takes the mod for *their* version of Minecraft:

| Minecraft | Newest mod for it | |
|---|---|---|
| 26.1 and newer, 1.21.11, 1.21.10, 1.21.8, 1.21.7, 1.21.5, 1.21.4, 1.21.1, 1.21 | 2.7.x | works |
| 1.21.9 | 2.6.x | works |
| 1.21.6, 1.21.3, 1.21.2 | 2.5.x | only if you [allow it](#allow-25x) |

### Allow 2.5.x

Set `backwards_compatibility = true` in the [settings](#settings). It isn't on by itself, because that version has a **weaker encryption**. Nobody can simply listen in. But someone who controls the internet connection of such a player (a strange Wi-Fi, for example) could disturb what they say, and with a lot of effort find out what they hear, also from others.

If that is no problem for you and your friends, turn it on. It changes nothing for the connections of players with a newer mod.

## Settings

In the launcher, click **Config** next to the plugin. Or change `plugins/Simple Voice Chat/config.toml`, which the first start makes with an explanation for every setting, and run `/plugin reload Simple Voice Chat`.

<details>
<summary><b>The most useful settings, and permissions</b></summary>

| Setting | Normally | |
|---|---|---|
| `port` | `24454` | also change it in `gourd.toml` |
| `max_voice_distance` | `48` | how far voices reach, in blocks |
| `whisper_distance` | `24` | the same for whispering |
| `enable_groups` | `true` | |
| `permanent_groups` | none | groups that are always there: `[{ name = "Lobby", type = "open" }]` |
| `everyone_may_speak` | `true` | `false`: only with the permission `voicechat.speak`. The same for listening and groups |
| `backwards_compatibility` | `false` | `true`: also players with version 2.5.x of the mod, see [above](#allow-25x) |
| `force_voice_chat` | `false` | `true`: nobody can play without the mod |
| `voice_host` | `""` | if players reach the voice port at another address than the game, for example with a tunnel |

Permissions: `voicechat.speak`, `voicechat.listen`, `voicechat.groups` (only matter if the settings above say so) and `voicechat.admin` (the commands for operators). Operators have all of them.

</details>

## It doesn't work

| What you see | What to do |
|---|---|
| The log says that the plugin is not allowed to take packets | The lines in `gourd.toml` are missing, or the port is another one. |
| The log says that no voice packets of someone arrive | UDP is blocked between them and you, see [friends over the internet](#friends-over-the-internet). Some hosters give you only certain ports; use one of them as `port`. |
| *Please install version 2.6.x or 2.7.x* | The player has an older mod, see [which versions work](#which-versions-work). The log says which one it is. |
| Connected, but silent | Press **V** and look at the microphone in the settings of the mod. `/voicechat status` tells whether someone is muted or has the sound off. |

## What it can't do

- Bedrock Edition: there is no such mod.
- Add-ons of the mod for servers (recorders, radios, music discs...). They are written for other servers.
- Proxies such as Velocity are untested. The voice port has to be reachable by players directly.
- Versions of the mod before 2.5.
- What players say isn't recorded or checked. The server can't stop people from recording with other programs.

## For developers

[docs/PROTOCOL.md](docs/PROTOCOL.md) describes how mod and server talk.

<details>
<summary><b>Build it yourself</b></summary>

With [Rust](https://rustup.rs) and `gourd`, in this folder:

```bash
rustup target add wasm32-unknown-unknown
gourd build-plugin . --to path/to/your/plugins
```

</details>

<details>
<summary><b>Run the tests</b></summary>

`cargo test` checks the parts. The tests in `server-tests` start real servers and join them with made-up players who do everything the mod does (the first run builds the whole server and takes some minutes):

```bash
cd server-tests
cargo test
cargo test --release --test load -- --nocapture --ignored   # what 50 speakers cost
```

With the plugin ViaVersion they also join with every older version of Minecraft:

```bash
GOURD_VIAVERSION=path/to/gourd_viaversion.wasm cargo test --test minecraft -- --ignored
```

To try a server alone, let a parrot join, who repeats what it hears after a second (needs `online_mode = false`):

```bash
cargo run --release --example parrot 127.0.0.1:25565
```

</details>

## More for Gourd

| Project | What it does |
|---|---|
| [Gourd](https://github.com/SoloHandCoder/gourd) | the Minecraft server itself, with its launcher |
| [Skript](https://github.com/SoloHandCoder/gourd-skript) | your own commands, menus and events in plain English |
| [ViaVersion](https://github.com/SoloHandCoder/gourd-viaversion) | older versions of Minecraft can join |
| [Geyser](https://github.com/SoloHandCoder/gourd-geyser) | Bedrock Edition can join, from phones, consoles and Windows |

## License

[MIT](LICENSE). Written from scratch and contains no code of the [Simple Voice Chat](https://modrinth.com/plugin/simple-voice-chat) mod.

Not made or approved by its author, Mojang or Microsoft.
