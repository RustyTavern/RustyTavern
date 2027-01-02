# Copying characters and chats to another server

Settings, Copy to another server takes chosen characters and chats to another RustyTavern server (OPS-14), such as the one on a phone, without the rest of the data folder.

## How to use it

On the server that has the data, pick characters (with or without all their chats) and single chats. The page shows what they need and about how large it is. Then either:

- **Make a copy link**, and paste or type it on the other server under "Copy to here". That server downloads the copy itself, so it must be able to reach the first one. It asks once to allow the address, as for a model connection.
- **Save as a file**, carry the file over, and choose it on the other server.

A link looks like `http://192.168.1.20:8800/#/copy/ABCD-EFGH-JKMN`. It works for an hour, as often as needed, until you press "Stop sharing" or the server restarts. Anyone who has the link and can reach the server can take that copy, and nothing else. Over plain `http://` the copy crosses the network unencrypted; use it on a network you trust, or see [https.md](https.md).

## What comes along

- The characters with every card version, image, file from a CHARX card, tag, source link, collection and private note, and the other characters in the chats, also ones in the trash.
- The chats with all branches, alternate replies, edit history, attached images, the summary, members, folder and collections.
- The lorebooks, personas and presets that the chats and characters use, and your defaults for those three. A default is only taken over where the other server has none.
- The memory books of those chats, groups and characters, with every version of each memory and the SillyTavern data kept with an imported one. The size and the result count both the books and the memories.
- The trackers that are on in those chats or have a state there, with the state of every message.
- The settings of those characters, groups, chats and presets.

Never: connections and their keys, settings that choose a connection, accounts, passwords, paired devices, approved addresses, extension data, your other settings.

## Copying again

Nothing on the receiving server is changed or replaced. A copy adds what is missing:

- New messages join the chat that is already there. If the chat only continued on the sending side, it moves on to the new end. If it went on in both places, it stays where it is and the new messages are another branch.
- Tags, collections, folders and private notes are taken over with a new character or chat, and not changed on one that is already here.
- New card versions are added to the version list; the current version stays. A version that is there without the files of its CHARX card, because an older RustyTavern took it, gets them.
- New memories join the book that is already there. A memory about messages of a chat that is not in the copy goes along without its link to them, so it hides nothing there. That stays so when the chat is copied later.
- A fact or relationship that ended since the last copy ends there too, unless it was changed on the receiving server. Then it stays as it is, and what replaced it stands beside it.
- A tracker that is already there keeps its fields and its switch in each chat. New messages bring their states, and a state changed on the receiving server stays.
- A combined memory that is new there turns off the memories it was made from, as it did on the sending side. If one of those was changed on the receiving server or is in another book there, or another memory there already stands for it, they all stay as they are and the combined memory arrives turned off. A memory about messages that its character did not hear stays off when their chat is not in the copy. So it does when it is about messages of a chat that is not in the copy and they still cover those messages there. A memory it was made from that is in the trash on the sending side does not come along, so its part of the story is only in the combined memory then.
- A record that was edited since the last copy is counted in the result and kept as it is here.
- A character or chat in the trash stays there. New memories in its book wait with its messages, and so do new memories, facts and relationships in other books that are about its messages, and combined memories made from one that waits. They come along with the next copy after it is restored. Until then, the other memories that such a combined memory was made from stay on. If the combined memory covers no messages and one of those does, they stay on and it arrives turned off. One deleted for good is copied again.
- The receiving server's tag rules apply, as in any import.

Before anything is added the database is backed up (`before-copy` in the backups list), and everything is added in one step. A copy that breaks off, is stopped or turns out damaged adds nothing and can be run again. Images that were already unpacked stay in the image store, where the next try finds them.

## How it works

Code: `crates/rt-store/src/copy/` (what goes along, storing it), `crates/rt-server/src/copy/` (the file, links, the background job).

- **Ids.** Row ids differ between servers, so every copied record has a uid that is the same on both, in `copied_records`. It is assigned the first time a record is copied out. The receiver also keeps the sending server's id, the record's id and revision there, and its own revision right after the copy. A later push back can compare those: equal revisions mean the record has not changed since.
- **The file** is a zip: `bundle.json` (format, version, server id; version 2 only when a message is for some members to hear, which older servers would show to everybody), `records.json`, and `blobs/<blake3>` for each image and card file. The receiver checks all of it: hashes, uids, that every reference stays inside the copy, card and setting formats.
- **The receiver always downloads.** The Android server listens on the phone only, so nothing can push to it.
- **The code** has 58 random bits. Only its hash is kept, in memory. It is in the link's fragment and in request bodies, so it is not in logs.
