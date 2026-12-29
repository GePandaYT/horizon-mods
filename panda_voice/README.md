# Panda Voice

Voice chat: talk to the people near you, and to your group wherever they are.

- **Works on servers with Simple Voice Chat** (2.6 and 2.7), together with players of the Java mod: nearby voices, whispering, groups with or without a password.
- **Works where the server has no voice chat** too: players with this mod hear each other there, near by and in groups.
- **Everyone has their own volume**, from silent to twice as loud, and a mute button.
- **A clear microphone**: noise suppression, automatic level, a test in which you hear yourself, push to talk or by voice.
- **Signs** beside the names show who is talking and who has turned everything off.
- Keys: V opens the menu, Caps Lock talks, M mutes the microphone, J turns everything off. English and German.

## What it can access

- **Microphone and speakers**, open only while you are connected to a voice chat or have its menu open. Nothing is recorded.
- **Servers with Simple Voice Chat:** your voice goes to the voice address that server names, as with the Java mod.
- **Servers without one:** the mod connects to its relay (`panda-voice.gepanda.workers.dev`, run by the author at Cloudflare). To prove your Minecraft account it sends your public profile and chat key, both signed by Mojang, never your sign-in. The relay knows the Minecraft server only by a hash of its address, passes voices on to those near you and to your group, and stores nothing. The connection is encrypted up to the relay, but not end to end. A switch in the settings turns this off.
- **Mojang** (`sessionserver.mojang.com`, `api.minecraftservices.com`): for the signed profile and key above.
- **Files:** its settings in `horizon-mod-data/panda_voice/`, and a short log in `logs/panda-voice.txt` (times, and how many people a server listed).

Check a server's rules before you use voice chat there.

New code, written from scratch. It speaks the protocol of [Simple Voice Chat](https://modrinth.com/plugin/simple-voice-chat) by henkelmax, without code, sounds or pictures from it; the message layouts were compared with the MIT-licensed Navi's Voice Chat by Navitank. Not affiliated with either. Written with the help of an AI (Claude).
