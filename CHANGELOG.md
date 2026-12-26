# Changelog

Notable changes to RustyTavern. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and versions follow [Semantic Versioning](https://semver.org/). Before 1.0, any release can break data formats or the API; the notes say when one does and how to move over.

GitHub release notes list every merged pull request, grouped by label (`.github/release.yml`). This file is the short, human version.

## [Unreleased]

## [0.4.1] - 2026-12-26

### Bug Fixes

* **chat:** stop an open chat with a summary from reloading in a loop ([#932](https://github.com/RustyTavern/RustyTavern/issues/932)) ([f84c757](https://github.com/RustyTavern/RustyTavern/commit/f84c757c25bba8f4341c3a087911bac1b129835db569e004434efc60b20db028))
* **ci:** clear the clippy errors new in Rust 1.101 ([#934](https://github.com/RustyTavern/RustyTavern/issues/934)) ([d1e670a](https://github.com/RustyTavern/RustyTavern/commit/d1e670a174ef94d836bc306abf52255cde79a9baf074859feb43296976f70433))

## [0.4.0] - 2026-12-24

### Features

* **desktop:** use the desktop app with a server on another computer ([#730](https://github.com/RustyTavern/RustyTavern/issues/730)) ([1809047](https://github.com/RustyTavern/RustyTavern/commit/1809047cf0c91fe274be2b6aa1faefda0d83bb37a0cfc7333ddd90d94c24e28d)), closes [#727](https://github.com/RustyTavern/RustyTavern/issues/727) [#729](https://github.com/RustyTavern/RustyTavern/issues/729)
* **extensions:** add a catalog, install by address and update notices ([#694](https://github.com/RustyTavern/RustyTavern/issues/694)) ([c6bcdbe](https://github.com/RustyTavern/RustyTavern/commit/c6bcdbe3436c0888a6e7b6ef1b8106fd207883893a327ab734b2226dd2e89ee3)), closes [#121](https://github.com/RustyTavern/RustyTavern/issues/121)
* **extensions:** build character cards with your model in the card creator ([#720](https://github.com/RustyTavern/RustyTavern/issues/720)) ([720b07f](https://github.com/RustyTavern/RustyTavern/commit/720b07f498294f7526e7d4e34631fc5b262f3babd86095024643898a58463721))
* **extensions:** let extensions draw under messages ([#688](https://github.com/RustyTavern/RustyTavern/issues/688)) ([a407864](https://github.com/RustyTavern/RustyTavern/commit/a4078644c8324d716e0317a1455bb3f104ec589bcc96719398f78b9c0b87c048)), closes [#192](https://github.com/RustyTavern/RustyTavern/issues/192)
* **extensions:** run Dice, Objective and WTracker from SillyTavern in a sandbox ([#709](https://github.com/RustyTavern/RustyTavern/issues/709)) ([a196f43](https://github.com/RustyTavern/RustyTavern/commit/a196f43c068d92b9d2c539fa7ca60aa20d621d5c70deb40c5347e8b353fbdee7)), closes [#126](https://github.com/RustyTavern/RustyTavern/issues/126) [#696](https://github.com/RustyTavern/RustyTavern/issues/696)
* **extensions:** run extensions in the server, with hooks and routes ([#699](https://github.com/RustyTavern/RustyTavern/issues/699)) ([66af2e2](https://github.com/RustyTavern/RustyTavern/commit/66af2e2d0db0f71deb9077c68aa6bdfa9a4cefa5a44bc149eed0eb3686f88dde)), closes [#121](https://github.com/RustyTavern/RustyTavern/issues/121) [#409](https://github.com/RustyTavern/RustyTavern/issues/409) [#711](https://github.com/RustyTavern/RustyTavern/issues/711) [#714](https://github.com/RustyTavern/RustyTavern/issues/714)
* give models tools, state and first calls from a preset ([#691](https://github.com/RustyTavern/RustyTavern/issues/691)) ([818dd05](https://github.com/RustyTavern/RustyTavern/commit/818dd05ec26aa27170bcacdca35fbf1a05b17338bba1ebe45d77450b867bcfe1))

### Bug Fixes

* **chat:** show images and videos linked in greetings and messages ([#726](https://github.com/RustyTavern/RustyTavern/issues/726)) ([6691c02](https://github.com/RustyTavern/RustyTavern/commit/6691c020c3a322684258576f6b530187a37c69a5415af44445ac14d52be3b78e)), closes [#723](https://github.com/RustyTavern/RustyTavern/issues/723) [#724](https://github.com/RustyTavern/RustyTavern/issues/724)
* **desktop:** stop all of the server's work when the desktop app stops it ([#747](https://github.com/RustyTavern/RustyTavern/issues/747)) ([b6d17d2](https://github.com/RustyTavern/RustyTavern/commit/b6d17d2d6cc5d7c380e5cb668d9aadb5eee15d6746fcffa5d21230bfa1801474)), closes [#734](https://github.com/RustyTavern/RustyTavern/issues/734) [#730](https://github.com/RustyTavern/RustyTavern/issues/730)
* **extensions:** skip passing messages in a fast scroll on slow devices ([#700](https://github.com/RustyTavern/RustyTavern/issues/700)) ([02fb921](https://github.com/RustyTavern/RustyTavern/commit/02fb92182109ba6b4d3b524852a28bfa686c6a05f8ea37fe640e6b06acc343bd)), closes [#695](https://github.com/RustyTavern/RustyTavern/issues/695) [#688](https://github.com/RustyTavern/RustyTavern/issues/688)
* **presets:** keep edits made while the last one is still saving ([#701](https://github.com/RustyTavern/RustyTavern/issues/701)) ([3daaed0](https://github.com/RustyTavern/RustyTavern/commit/3daaed009669b8efcba57af33b034da41534e32c39f41feee2dc162711d2e452)), closes [#698](https://github.com/RustyTavern/RustyTavern/issues/698) [#690](https://github.com/RustyTavern/RustyTavern/issues/690) [#693](https://github.com/RustyTavern/RustyTavern/issues/693)
* **prompts:** fill in {{user}} and {{char}} in previews, groups, summaries, lorebook keys and exports ([#715](https://github.com/RustyTavern/RustyTavern/issues/715)) ([909791a](https://github.com/RustyTavern/RustyTavern/commit/909791a8b4247956e4a8f5664ad7022210be0a168a057063ed2305644cca5072)), closes [#702](https://github.com/RustyTavern/RustyTavern/issues/702) [#703](https://github.com/RustyTavern/RustyTavern/issues/703) [#704](https://github.com/RustyTavern/RustyTavern/issues/704) [#705](https://github.com/RustyTavern/RustyTavern/issues/705) [#706](https://github.com/RustyTavern/RustyTavern/issues/706) [#707](https://github.com/RustyTavern/RustyTavern/issues/707) [#702](https://github.com/RustyTavern/RustyTavern/issues/702) [#712](https://github.com/RustyTavern/RustyTavern/issues/712) [#703](https://github.com/RustyTavern/RustyTavern/issues/703) [#704](https://github.com/RustyTavern/RustyTavern/issues/704) [#705](https://github.com/RustyTavern/RustyTavern/issues/705) [#706](https://github.com/RustyTavern/RustyTavern/issues/706) [#707](https://github.com/RustyTavern/RustyTavern/issues/707) [#708](https://github.com/RustyTavern/RustyTavern/issues/708) [#704](https://github.com/RustyTavern/RustyTavern/issues/704)
* **web:** show one notice for all new replies instead of one per reply ([#737](https://github.com/RustyTavern/RustyTavern/issues/737)) ([df61cdb](https://github.com/RustyTavern/RustyTavern/commit/df61cdbbd8c2f6ba38bc70e7b0fb8c051139da1d9c067e3ab7822db3187989d4)), closes [#736](https://github.com/RustyTavern/RustyTavern/issues/736)

## [0.3.0] - 2026-12-23

### Features

* add extensions, tools for models, guided replies, themes and more model services ([#686](https://github.com/RustyTavern/RustyTavern/issues/686)) ([8224ed6](https://github.com/RustyTavern/RustyTavern/commit/8224ed6d3d8044c1aee61e375eefc05949ea8cbce8fb0fdf8f14bf2f3b5a1373)), closes [#10](https://github.com/RustyTavern/RustyTavern/issues/10) [#11](https://github.com/RustyTavern/RustyTavern/issues/11) [#22](https://github.com/RustyTavern/RustyTavern/issues/22) [#33](https://github.com/RustyTavern/RustyTavern/issues/33) [#46](https://github.com/RustyTavern/RustyTavern/issues/46) [#55](https://github.com/RustyTavern/RustyTavern/issues/55) [#72](https://github.com/RustyTavern/RustyTavern/issues/72) [#74](https://github.com/RustyTavern/RustyTavern/issues/74) [#75](https://github.com/RustyTavern/RustyTavern/issues/75) [#97](https://github.com/RustyTavern/RustyTavern/issues/97) [#106](https://github.com/RustyTavern/RustyTavern/issues/106) [#107](https://github.com/RustyTavern/RustyTavern/issues/107) [#120](https://github.com/RustyTavern/RustyTavern/issues/120) [#122](https://github.com/RustyTavern/RustyTavern/issues/122) [#123](https://github.com/RustyTavern/RustyTavern/issues/123) [#124](https://github.com/RustyTavern/RustyTavern/issues/124) [#181](https://github.com/RustyTavern/RustyTavern/issues/181) [#187](https://github.com/RustyTavern/RustyTavern/issues/187) [#190](https://github.com/RustyTavern/RustyTavern/issues/190) [#236](https://github.com/RustyTavern/RustyTavern/issues/236) [#336](https://github.com/RustyTavern/RustyTavern/issues/336) [#433](https://github.com/RustyTavern/RustyTavern/issues/433) [#485](https://github.com/RustyTavern/RustyTavern/issues/485) [#543](https://github.com/RustyTavern/RustyTavern/issues/543) [#545](https://github.com/RustyTavern/RustyTavern/issues/545) [#566](https://github.com/RustyTavern/RustyTavern/issues/566) [#568](https://github.com/RustyTavern/RustyTavern/issues/568) [#599](https://github.com/RustyTavern/RustyTavern/issues/599) [#586](https://github.com/RustyTavern/RustyTavern/issues/586) [#595](https://github.com/RustyTavern/RustyTavern/issues/595) [#597](https://github.com/RustyTavern/RustyTavern/issues/597) [#605](https://github.com/RustyTavern/RustyTavern/issues/605) [#632](https://github.com/RustyTavern/RustyTavern/issues/632) [#633](https://github.com/RustyTavern/RustyTavern/issues/633) [#634](https://github.com/RustyTavern/RustyTavern/issues/634) [#645](https://github.com/RustyTavern/RustyTavern/issues/645) [#647](https://github.com/RustyTavern/RustyTavern/issues/647) [#648](https://github.com/RustyTavern/RustyTavern/issues/648) [#649](https://github.com/RustyTavern/RustyTavern/issues/649) [#651](https://github.com/RustyTavern/RustyTavern/issues/651) [#652](https://github.com/RustyTavern/RustyTavern/issues/652) [#653](https://github.com/RustyTavern/RustyTavern/issues/653) [#657](https://github.com/RustyTavern/RustyTavern/issues/657) [#658](https://github.com/RustyTavern/RustyTavern/issues/658) [#663](https://github.com/RustyTavern/RustyTavern/issues/663) [#668](https://github.com/RustyTavern/RustyTavern/issues/668) [#669](https://github.com/RustyTavern/RustyTavern/issues/669) [#670](https://github.com/RustyTavern/RustyTavern/issues/670) [#674](https://github.com/RustyTavern/RustyTavern/issues/674) [#677](https://github.com/RustyTavern/RustyTavern/issues/677) [#679](https://github.com/RustyTavern/RustyTavern/issues/679) [#690](https://github.com/RustyTavern/RustyTavern/issues/690) [#702](https://github.com/RustyTavern/RustyTavern/issues/702) [#121](https://github.com/RustyTavern/RustyTavern/issues/121) [#125](https://github.com/RustyTavern/RustyTavern/issues/125) [#126](https://github.com/RustyTavern/RustyTavern/issues/126) [#185](https://github.com/RustyTavern/RustyTavern/issues/185) [#192](https://github.com/RustyTavern/RustyTavern/issues/192) [#404](https://github.com/RustyTavern/RustyTavern/issues/404) [#409](https://github.com/RustyTavern/RustyTavern/issues/409) [#610](https://github.com/RustyTavern/RustyTavern/issues/610) [#584](https://github.com/RustyTavern/RustyTavern/issues/584)

### Bug Fixes

* **store:** an abandoned read no longer breaks later ones ([#665](https://github.com/RustyTavern/RustyTavern/issues/665)) ([4dc6ac1](https://github.com/RustyTavern/RustyTavern/commit/4dc6ac184f0d0ad96c0cf7b8b847ad6fa6c30904dddcb5aa1241b698f876b72e)), closes [#655](https://github.com/RustyTavern/RustyTavern/issues/655) [#661](https://github.com/RustyTavern/RustyTavern/issues/661)

## [0.2.1] - 2026-12-23

### Bug Fixes

* **chat:** a sent message no longer shows twice when a reload beats the stream ([#573](https://github.com/RustyTavern/RustyTavern/issues/573)) ([3a087be](https://github.com/RustyTavern/RustyTavern/commit/3a087beb8adc1b412d4391f4b90efa07d4c92984a3b816154284d226b8ee5764)), closes [#555](https://github.com/RustyTavern/RustyTavern/issues/555) [#555](https://github.com/RustyTavern/RustyTavern/issues/555)
* **chat:** stopping an empty regenerate returns to the reply shown before ([#631](https://github.com/RustyTavern/RustyTavern/issues/631)) ([11ee4ce](https://github.com/RustyTavern/RustyTavern/commit/11ee4ce8a9c32aef9d0daf74fc9ede990677fb496c11b2813b80e10c8958ce83)), closes [#565](https://github.com/RustyTavern/RustyTavern/issues/565) [#187](https://github.com/RustyTavern/RustyTavern/issues/187)
* **desktop:** keep the sign-in and stop crashing when the Servo window closes ([#594](https://github.com/RustyTavern/RustyTavern/issues/594)) ([f25fa35](https://github.com/RustyTavern/RustyTavern/commit/f25fa350b2e4017d06acd0f77b80458b2020c20ea07a74ebc5fbcdfe6a26550e)), closes [#572](https://github.com/RustyTavern/RustyTavern/issues/572) [#583](https://github.com/RustyTavern/RustyTavern/issues/583) [#583](https://github.com/RustyTavern/RustyTavern/issues/583)
* **e2e:** stop summary catch-up test flaking ([#614](https://github.com/RustyTavern/RustyTavern/issues/614)) ([c80fd60](https://github.com/RustyTavern/RustyTavern/commit/c80fd605dc745c682ac9d26c006e76d6d8ed571c854869c9b930756efbcefc34)), closes [#613](https://github.com/RustyTavern/RustyTavern/issues/613)
* **trash:** delete used records forever and keep the cleanup running ([#617](https://github.com/RustyTavern/RustyTavern/issues/617)) ([6f093fc](https://github.com/RustyTavern/RustyTavern/commit/6f093fc30b7c28a3cce09963a9c1c20377d30d5b043ec0cf0a64555b9e047cd3))
* **web:** keep a pick list open when the page scrolls under it ([#587](https://github.com/RustyTavern/RustyTavern/issues/587)) ([9a50943](https://github.com/RustyTavern/RustyTavern/commit/9a509437c08c5a13714544d9650e4661005742709e52a667b90edf4ec42c17d6)), closes [#531](https://github.com/RustyTavern/RustyTavern/issues/531) [#531](https://github.com/RustyTavern/RustyTavern/issues/531)
* **web:** keep new messages and other tabs' summaries when answers arrive late ([#626](https://github.com/RustyTavern/RustyTavern/issues/626)) ([49ad64f](https://github.com/RustyTavern/RustyTavern/commit/49ad64fb8b8a0badd3847b5658acd764e9b036424544bd8bd5c0f9425972bed9)), closes [#621](https://github.com/RustyTavern/RustyTavern/issues/621) [#622](https://github.com/RustyTavern/RustyTavern/issues/622) [#623](https://github.com/RustyTavern/RustyTavern/issues/623) [#624](https://github.com/RustyTavern/RustyTavern/issues/624) [#623](https://github.com/RustyTavern/RustyTavern/issues/623) [#624](https://github.com/RustyTavern/RustyTavern/issues/624) [#621](https://github.com/RustyTavern/RustyTavern/issues/621) [#623](https://github.com/RustyTavern/RustyTavern/issues/623) [#623](https://github.com/RustyTavern/RustyTavern/issues/623) [#622](https://github.com/RustyTavern/RustyTavern/issues/622) [#624](https://github.com/RustyTavern/RustyTavern/issues/624)

## [0.2.0] - 2026-12-22

### Added

- Import SillyTavern chat summaries.
- Update the chat summary automatically every N messages or when idle.
- Catch up a long chat's summary in ordered chunks.
- Group chats: choose per member whether they know only what happened while they were there. The request inspector shows what was left out.
- Keep and restore earlier versions of edited messages.
- Add a message without asking for a reply.
- Finish cut-off sentences after a token-limit stop (optional).
- Generation settings show their built-in values and explain each one.

### Changed

- Rotating database snapshots are compressed with zstd.
- On Windows, starting from Explorer opens no console window.

### Fixed

- Copying a group chat no longer brings back members who left.
- The prompt preview in a group chat follows the picked speaker.

### Features

* add AUR package for the Linux release ([#535](https://github.com/RustyTavern/RustyTavern/issues/535)) ([7938d71](https://github.com/RustyTavern/RustyTavern/commit/7938d712f86c74d2ca830bbe259b6718ce1ecf748c7daea9ee6796b4fd958c3e))
* **brand:** use the talking tankard logo for favicon, app icons and desktop icon ([#554](https://github.com/RustyTavern/RustyTavern/issues/554)) ([18dc40c](https://github.com/RustyTavern/RustyTavern/commit/18dc40ce181f374a139682c44d8a33b61da5b7ca010a292231e9e6ed7b327fdf))
* finish cut-off replies, explain generation settings and shrink backups ([#540](https://github.com/RustyTavern/RustyTavern/issues/540)) ([38c160d](https://github.com/RustyTavern/RustyTavern/commit/38c160dd8514cbaba74a43dd065d4ce07c1d309e449596b9065a0772e6061b60)), closes [#235](https://github.com/RustyTavern/RustyTavern/issues/235) [#426](https://github.com/RustyTavern/RustyTavern/issues/426) [#65](https://github.com/RustyTavern/RustyTavern/issues/65) [#489](https://github.com/RustyTavern/RustyTavern/issues/489) [#491](https://github.com/RustyTavern/RustyTavern/issues/491) [#533](https://github.com/RustyTavern/RustyTavern/issues/533) [#524](https://github.com/RustyTavern/RustyTavern/issues/524) [#514](https://github.com/RustyTavern/RustyTavern/issues/514) [#515](https://github.com/RustyTavern/RustyTavern/issues/515) [#516](https://github.com/RustyTavern/RustyTavern/issues/516) [#235](https://github.com/RustyTavern/RustyTavern/issues/235) [#426](https://github.com/RustyTavern/RustyTavern/issues/426) [#65](https://github.com/RustyTavern/RustyTavern/issues/65) [#489](https://github.com/RustyTavern/RustyTavern/issues/489) [#514](https://github.com/RustyTavern/RustyTavern/issues/514) [#515](https://github.com/RustyTavern/RustyTavern/issues/515) [#516](https://github.com/RustyTavern/RustyTavern/issues/516) [#524](https://github.com/RustyTavern/RustyTavern/issues/524)
* group members know only what they saw, message edit history, and send without reply ([#534](https://github.com/RustyTavern/RustyTavern/issues/534)) ([d41037e](https://github.com/RustyTavern/RustyTavern/commit/d41037e3de7d1036c045c968effa36d2a9c75866cdc7b3bff7d42743f3a21f1b)), closes [#503](https://github.com/RustyTavern/RustyTavern/issues/503) [#504](https://github.com/RustyTavern/RustyTavern/issues/504) [#505](https://github.com/RustyTavern/RustyTavern/issues/505) [#506](https://github.com/RustyTavern/RustyTavern/issues/506) [#528](https://github.com/RustyTavern/RustyTavern/issues/528) [#522](https://github.com/RustyTavern/RustyTavern/issues/522) [#523](https://github.com/RustyTavern/RustyTavern/issues/523) [#525](https://github.com/RustyTavern/RustyTavern/issues/525) [#529](https://github.com/RustyTavern/RustyTavern/issues/529) [#521](https://github.com/RustyTavern/RustyTavern/issues/521) [#503](https://github.com/RustyTavern/RustyTavern/issues/503) [#506](https://github.com/RustyTavern/RustyTavern/issues/506) [#522](https://github.com/RustyTavern/RustyTavern/issues/522) [#523](https://github.com/RustyTavern/RustyTavern/issues/523) [#525](https://github.com/RustyTavern/RustyTavern/issues/525)
* **scripts:** add scripts/update to fetch, check out and rebuild ([#559](https://github.com/RustyTavern/RustyTavern/issues/559)) ([878be9e](https://github.com/RustyTavern/RustyTavern/commit/878be9e2a7c48a94997c9d8204b73f05b7f84f3d74946bee7ec9942ed9aa3762))

### Bug Fixes

* **chat:** show group member changes right away ([#549](https://github.com/RustyTavern/RustyTavern/issues/549)) ([0817776](https://github.com/RustyTavern/RustyTavern/commit/081777667885c85b2afd8174d89a84af4e94aea51af0cee11b1d492f13cb7ba0)), closes [#541](https://github.com/RustyTavern/RustyTavern/issues/541)
* **desktop:** build the Servo window again and drop its flagged cookie version ([#569](https://github.com/RustyTavern/RustyTavern/issues/569)) ([2b32729](https://github.com/RustyTavern/RustyTavern/commit/2b3272903305052a400ec46ceffbfb51a5d2530db23777adb4be7b44cc9d2ad6)), closes [#429](https://github.com/RustyTavern/RustyTavern/issues/429) [#567](https://github.com/RustyTavern/RustyTavern/issues/567) [#567](https://github.com/RustyTavern/RustyTavern/issues/567)
* **server:** refuse requests for other host names when listening on localhost only ([#556](https://github.com/RustyTavern/RustyTavern/issues/556)) ([f7141a4](https://github.com/RustyTavern/RustyTavern/commit/f7141a4ea0fb3888723094178000bf944d4dbd74ff2da5a08506fc4c7b06a0e0)), closes [#120](https://github.com/RustyTavern/RustyTavern/issues/120)

## [0.1.1] - 2026-12-21

### Added

- Hide and unhide messages by slash command and message action.

### Changed

- The connection banner shows only after the connection has been down for 1 second, and is easier to read.
- Toasts appear at the top on phones.
- Dependency update: sha2 0.11.

## [0.1.0] - 2026-12-21

First public release, a pre-release.

### Added

- Server-owned chats: generations run and save on the server, survive closed tabs and dropped connections, and a stale device can never overwrite newer history.
- Solo and group chats with alternate replies (swipes), branches, continue, impersonate and regenerate.
- Generation through KoboldCpp and Ollama, with connections and presets that can be locked to a character, group or chat.
- World Info and lorebooks, attachable from the character editor and the chat.
- A character library built for thousands of cards: thumbnails, tags, sources and versions.
- SillyTavern import (read only) and export: PNG cards, chats, World Info, presets and Quick Reply sets.
- A request inspector showing what was sent to the model, with redaction.
- Desktop window (Servo, with the system webview as a fallback), a tray icon, and a mobile-first web client for phones and other browsers.
- Docker image and a headless server mode; multi-user accounts with passwords.
