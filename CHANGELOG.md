# Changelog

Notable changes to RustyTavern. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and versions follow [Semantic Versioning](https://semver.org/). Before 1.0, any release can break data formats or the API; the notes say when one does and how to move over.

GitHub release notes list every merged pull request, grouped by label (`.github/release.yml`). This file is the short, human version.

## [Unreleased]

## [0.6.0] - 2027-01-01

### Features

#### Chat

* pick who hears a message in a group ([#1178](https://github.com/RustyTavern/RustyTavern/issues/1178)) ([4248ee4](https://github.com/RustyTavern/RustyTavern/commit/4248ee4d2630dbc47218ae5a4d651a75b3d0ee35c3c3ab8ea424eb19f7335e7f))
* recall earlier messages when their words come up again ([#999](https://github.com/RustyTavern/RustyTavern/issues/999)) ([48973ae](https://github.com/RustyTavern/RustyTavern/commit/48973aea5e3190584cc2ae29bf03b6ff0b1daa3217ebaa00344f41db8a09cbff))
* show and edit a chat's trackers in a panel beside it ([#1009](https://github.com/RustyTavern/RustyTavern/issues/1009)) ([bbf1736](https://github.com/RustyTavern/RustyTavern/commit/bbf17369af626350f9368127459a441567e46e18eecd82563c40cde0fb6666ca))

#### Connections

* pick a KoboldCpp model per connection and load it when a reply needs it ([#1210](https://github.com/RustyTavern/RustyTavern/issues/1210)) ([ad68fb7](https://github.com/RustyTavern/RustyTavern/commit/ad68fb7fdee17869759ede834eb7535297073ab4d6920ca83efce181a1261c12))
* pick a model of a llama.cpp router per connection and load it when a reply needs it ([#1223](https://github.com/RustyTavern/RustyTavern/issues/1223)) ([857c943](https://github.com/RustyTavern/RustyTavern/commit/857c94363215de69da084f2c89dfeea4061a19ea917280a1d02eaac376923b11))
* set an API key once for all connections to the same server ([#1201](https://github.com/RustyTavern/RustyTavern/issues/1201)) ([6833cbe](https://github.com/RustyTavern/RustyTavern/commit/6833cbe8e517bfb77ecdfd56734ac803f2d4f0a9d97be73c3c7fa5ac0370c0e8))
* several profiles per connection, each with its own model and settings ([#1221](https://github.com/RustyTavern/RustyTavern/issues/1221)) ([ce9ad98](https://github.com/RustyTavern/RustyTavern/commit/ce9ad987bc9c645c1a42dee7f44b1553f2fbe28c6f8167a1b5a8a94cb793e590))

#### Desktop

* name every missing Linux library and offer to install them ([#1189](https://github.com/RustyTavern/RustyTavern/issues/1189)) ([caa4620](https://github.com/RustyTavern/RustyTavern/commit/caa4620256042b9ae3ce706e52057e00371fe3d0f4621656ead3b5a7aad5f2b8))
* pick files in RustyTavern's own file picker on Linux ([#1184](https://github.com/RustyTavern/RustyTavern/issues/1184)) ([578741f](https://github.com/RustyTavern/RustyTavern/commit/578741f54e5e9975e92b1f38608b151f0dd04ff7fedcf06ea208604d328f1758))

### Bug Fixes

* end replies from Grok thinking models where your name starts ([#1038](https://github.com/RustyTavern/RustyTavern/issues/1038)) ([35d5be0](https://github.com/RustyTavern/RustyTavern/commit/35d5be058b952f27d2d99dd5b70e7627a5f0c2299a7f1a3c1537bbea03a30f6b))
* find any part of a long message when searching by meaning ([#1145](https://github.com/RustyTavern/RustyTavern/issues/1145)) ([2a48f3a](https://github.com/RustyTavern/RustyTavern/commit/2a48f3aee36286e95ce2bf95fd6cc3c277e9d8a27e997f45fc11b66ef7e59112))
* give a retried stop the same answer as the first ([#1136](https://github.com/RustyTavern/RustyTavern/issues/1136)) ([b4adeb4](https://github.com/RustyTavern/RustyTavern/commit/b4adeb4d4618f4c953b26f0ba92d8dd3dd1dde5631b57746199c6af9bfae3585))
* keep the server running when the window crashes without a tray icon ([#1142](https://github.com/RustyTavern/RustyTavern/issues/1142)) ([adc0d7a](https://github.com/RustyTavern/RustyTavern/commit/adc0d7a1c977094ca7855f3daad75e7af9fdeb8894343e6add9f67046fd02c03))
* recall names that many earlier messages have ([#1137](https://github.com/RustyTavern/RustyTavern/issues/1137)) ([6207ebc](https://github.com/RustyTavern/RustyTavern/commit/6207ebc331db4c30fa4a23ea53d4459677ef2abe55ca87783c5ba85268adcf9b))
* show the prompt in the inspector when it does not fit ([#1154](https://github.com/RustyTavern/RustyTavern/issues/1154)) ([a62ed1c](https://github.com/RustyTavern/RustyTavern/commit/a62ed1c0c9e3931089e2fe06ca8261c66eb15be5a35ec4772b4220bc12c00dda))
* start and use http on Linux without ca-certificates ([#1146](https://github.com/RustyTavern/RustyTavern/issues/1146)) ([6e0e16c](https://github.com/RustyTavern/RustyTavern/commit/6e0e16c0ff4c34d4e0643b2af66e6fd733f2c54826a153ae1bfa879f0a9a3592))

#### Chat

* end a reply whose start or end cannot be saved ([#1053](https://github.com/RustyTavern/RustyTavern/issues/1053)) ([1fb7a9b](https://github.com/RustyTavern/RustyTavern/commit/1fb7a9ba8a3fcd75a4b4a9ddac12c681335654ba5da7f67fe5a4fda32f5cb238))
* keep a character in a group from answering for another ([#1003](https://github.com/RustyTavern/RustyTavern/issues/1003)) ([0b2b772](https://github.com/RustyTavern/RustyTavern/commit/0b2b77219b87ef7c8ae0d6b8f8ca2c71965d6470e382707c5a90d7827e0407d8))
* keep a character who joins a group in the scene of the chat ([#1032](https://github.com/RustyTavern/RustyTavern/issues/1032)) ([29a09fa](https://github.com/RustyTavern/RustyTavern/commit/29a09fa95c84d2043b812e0f3e7a46756d711f3bb782b733156e5cacbb3140ef))
* keep a connection working after a reply crashes ([#1025](https://github.com/RustyTavern/RustyTavern/issues/1025)) ([ec36656](https://github.com/RustyTavern/RustyTavern/commit/ec36656656c314d84742e4ef7889405eb216ee803a2ad8398fefec7139096683))
* keep deleted messages a group member missed out of their prompt ([#1061](https://github.com/RustyTavern/RustyTavern/issues/1061)) ([1132008](https://github.com/RustyTavern/RustyTavern/commit/1132008e28d5bb6f105f0c944ed30b60772266e47d61523347a4695fa5f8abec))
* keep hidden messages a group member missed out of their prompt ([#1022](https://github.com/RustyTavern/RustyTavern/issues/1022)) ([10dfb2a](https://github.com/RustyTavern/RustyTavern/commit/10dfb2a7de7e1ccca240ce271540bfc9cb6e934e8aa42e00f2564e5da14d47c2))
* keep saying that a model is loading while a reply waits for it ([#1232](https://github.com/RustyTavern/RustyTavern/issues/1232)) ([66440d7](https://github.com/RustyTavern/RustyTavern/commit/66440d700eebb812bedeab68b00c96a065bf79e0a0951881a6da9ec11e6335fd))
* keep summaries and memories of deleted messages from group members who missed them ([#1081](https://github.com/RustyTavern/RustyTavern/issues/1081)) ([3fb3fde](https://github.com/RustyTavern/RustyTavern/commit/3fb3fdeda59c3e3b763c3212b1c8cfe1c8df66570a95b7c6fe0ba4586830d963))
* never send a reply without the newest message ([#1026](https://github.com/RustyTavern/RustyTavern/issues/1026)) ([64f388e](https://github.com/RustyTavern/RustyTavern/commit/64f388e0781f7dba35c938a4e0398450f004e0a633bcf861919971433e8cf74c))
* stop the error raised in the browser on every message send ([#1120](https://github.com/RustyTavern/RustyTavern/issues/1120)) ([5927fd8](https://github.com/RustyTavern/RustyTavern/commit/5927fd80dd90584c87e31b1ca3348c6c4116a515cbee3af0535499f80ba040ca))

#### Connections

* check a connection again after its server swapped the model ([#1243](https://github.com/RustyTavern/RustyTavern/issues/1243)) ([1a34687](https://github.com/RustyTavern/RustyTavern/commit/1a346874605e96620f7cc17322500ece0eac1b7ed899b927e2e8e3124d65e9e5))
* say when a connection could not be checked at a new address ([#1214](https://github.com/RustyTavern/RustyTavern/issues/1214)) ([7db6274](https://github.com/RustyTavern/RustyTavern/commit/7db6274d04f8cd3c85b2c81a5dd2dba5d40b33407c2a2c5df7ab05eba233512b))
* show the whole Add connection dialog in the Servo window ([#1091](https://github.com/RustyTavern/RustyTavern/issues/1091)) ([ab89f7f](https://github.com/RustyTavern/RustyTavern/commit/ab89f7f7019bec2596e0a9071d68e1c7c30041f73d56e127c97c89d4422e53da))
* use a KoboldCpp config that took too long to load once it is up ([#1253](https://github.com/RustyTavern/RustyTavern/issues/1253)) ([8e4e8bb](https://github.com/RustyTavern/RustyTavern/commit/8e4e8bbb51ee6045c6abbcdbad60ad6abfc242863fff9bd6cb858ca0c8476eef))
* use the whole context of a llama.cpp slot ([#1245](https://github.com/RustyTavern/RustyTavern/issues/1245)) ([1dd30b6](https://github.com/RustyTavern/RustyTavern/commit/1dd30b62266f78abd96ac4ca1be7d66f77052242f789920a36a8b1e7a84a5a25))

#### Desktop

* close the Servo window at once, without a crash ([#1143](https://github.com/RustyTavern/RustyTavern/issues/1143)) ([d0362e8](https://github.com/RustyTavern/RustyTavern/commit/d0362e858d02d5fc9dbd134ec42605230b0cd32468680b4a855a2e9b03f7b3c2))
* close the window on Linux instead of leaving it blank or hiding the app for good ([#1096](https://github.com/RustyTavern/RustyTavern/issues/1096)) ([1e6cc05](https://github.com/RustyTavern/RustyTavern/commit/1e6cc05e2b6a93fb66da630b1ba0ab8f5b33a4f9d2cffe302952d4eed195700a))
* open the Servo window inside a small screen ([#1151](https://github.com/RustyTavern/RustyTavern/issues/1151)) ([c609efe](https://github.com/RustyTavern/RustyTavern/commit/c609efe983745a2bef2bd8a5886921408014c4f4d22efcfa24074c273eeadc38))
* open the Servo window on Windows without a graphics card maker's driver ([#1187](https://github.com/RustyTavern/RustyTavern/issues/1187)) ([550422f](https://github.com/RustyTavern/RustyTavern/commit/550422f14f03235aab51828a1202d29389d1cc04205271b5a7566aa4e5cfbd9a))
* start on Linux without WebKitGTK or GTK installed ([#1105](https://github.com/RustyTavern/RustyTavern/issues/1105)) ([62994c7](https://github.com/RustyTavern/RustyTavern/commit/62994c7397d8f47ad031450c978f08dfd5be477716316dd516bad13e34ad26ba))
* start on Windows without the Visual C++ runtime installed ([#1185](https://github.com/RustyTavern/RustyTavern/issues/1185)) ([d23cfef](https://github.com/RustyTavern/RustyTavern/commit/d23cfefc8dd057fe2563fd372033c18ca5342a178bdbf7ace5a48bf9a2ded377)), closes [#1168](https://github.com/RustyTavern/RustyTavern/issues/1168)

#### Groups

* keep a message made private at the last moment out of a character's reply ([#1248](https://github.com/RustyTavern/RustyTavern/issues/1248)) ([8316892](https://github.com/RustyTavern/RustyTavern/commit/83168920b5721541dc94fff54fb31fab15d268f9a9a5bcec3ee4903b84b72314))
* keep whispers out of a message of yours that the model continues ([#1240](https://github.com/RustyTavern/RustyTavern/issues/1240)) ([0dbdb9a](https://github.com/RustyTavern/RustyTavern/commit/0dbdb9afe6c1ffa80a66609f3d429ebb0e810b6a4bec862ed573364d7ed8b481))

#### Interface

* keep long names inside the chat connection dialog and dropdown lists ([#1220](https://github.com/RustyTavern/RustyTavern/issues/1220)) ([3b7ba72](https://github.com/RustyTavern/RustyTavern/commit/3b7ba723287b7b590e5f101f6cfc686b1f42395d74f395df36506d6dec7acdd9))

#### Memory

* keep a copy up to an early message small when a combined memory tells of later deleted ones ([#1249](https://github.com/RustyTavern/RustyTavern/issues/1249)) ([06cf9ff](https://github.com/RustyTavern/RustyTavern/commit/06cf9ff7b72fed577d48b808412252b92e4f413987e69d951f90d0271d12d589))
* keep a copy up to an early message small when a memory tells of later deleted ones ([#1241](https://github.com/RustyTavern/RustyTavern/issues/1241)) ([0c97d14](https://github.com/RustyTavern/RustyTavern/commit/0c97d14afacf39acc473e4c09c2bbfa113c784161e48ce32b02a4a8afb720052))
* keep a group member's old fact in a copied chat ([#1138](https://github.com/RustyTavern/RustyTavern/issues/1138)) ([9f820f3](https://github.com/RustyTavern/RustyTavern/commit/9f820f3252dff0fa0bd9585f7c75aff35a98549d90f581a95b26489f97e3e8d7))
* keep a topic entry from a group member who missed a deleted message it tells of ([#1172](https://github.com/RustyTavern/RustyTavern/issues/1172)) ([aecdc7f](https://github.com/RustyTavern/RustyTavern/commit/aecdc7f1da88087ed01a464c157118177c1cfb7094d8521e0b824bace8cee5c6))
* keep the old fact for a group member who may have missed the change ([#1171](https://github.com/RustyTavern/RustyTavern/issues/1171)) ([ca39f65](https://github.com/RustyTavern/RustyTavern/commit/ca39f6585318ec365c7c39dcdb422d8a83fd8a6e06f4af776c773e2398eef3c4))
* keep the old fact for a group member who missed its change ([#1045](https://github.com/RustyTavern/RustyTavern/issues/1045)) ([70c727b](https://github.com/RustyTavern/RustyTavern/commit/70c727bbe0eaf51bb5c8df90708f35981cd7ff8276a5313dcda576289c105ff6))
* keep the out of date mark when an outdated summary is updated ([#1023](https://github.com/RustyTavern/RustyTavern/issues/1023)) ([98b022d](https://github.com/RustyTavern/RustyTavern/commit/98b022da96a31d7873f37ea0a8872bd5bb5eb2574bcae44291e3f240548c7b0b))
* keep what a group member missed out of a chat copied up to a message ([#1156](https://github.com/RustyTavern/RustyTavern/issues/1156)) ([bf964cc](https://github.com/RustyTavern/RustyTavern/commit/bf964cc1cfed8bbf10b29e60989c4984dd3c62b097ebd30ff59983c703d943af))
* mark a restored fact or combined memory out of date when its source changed since ([#1062](https://github.com/RustyTavern/RustyTavern/issues/1062)) ([3c804ca](https://github.com/RustyTavern/RustyTavern/commit/3c804ca63d6c445d68c6e0326f6c59229c41161270f551b6256118a91e117e9f))
* mark a restored memory out of date when a message changed since ([#1044](https://github.com/RustyTavern/RustyTavern/issues/1044)) ([8f30fcf](https://github.com/RustyTavern/RustyTavern/commit/8f30fcfc71e060ad86e6dc88ffd0efd6b27dd477bc7a769917183272fb087a48))
* mark a restored memory out of date when it misses a message ([#1021](https://github.com/RustyTavern/RustyTavern/issues/1021)) ([69a2cba](https://github.com/RustyTavern/RustyTavern/commit/69a2cba0076fef3c1ecd847143859071b71cb8f0506d875992d9a0eb3109433e))
* mark a restored summary out of date when a message it covers changed since ([#1070](https://github.com/RustyTavern/RustyTavern/issues/1070)) ([003b161](https://github.com/RustyTavern/RustyTavern/commit/003b161b63654918a5a8c32283644ca7b7804b1892acbfc3b5369587f23f58e3))
* mark a restored summary out of date when it misses a message shown since ([#1064](https://github.com/RustyTavern/RustyTavern/issues/1064)) ([c6a98aa](https://github.com/RustyTavern/RustyTavern/commit/c6a98aa0a437538ecb0ffb7c6d7fee1cb935d7a2f4390344ef2c800578af77e8))
* mark a summary out of date when a reply it covers is continued, not when a regenerate gives no text ([#1076](https://github.com/RustyTavern/RustyTavern/issues/1076)) ([bbfa5c8](https://github.com/RustyTavern/RustyTavern/commit/bbfa5c8259a98749ed7551bb2fa9b2e69050b63ebe8499a30356a4f547d2b1d2))
* save a summary by hand after its last message was deleted ([#1048](https://github.com/RustyTavern/RustyTavern/issues/1048)) ([7da3be0](https://github.com/RustyTavern/RustyTavern/commit/7da3be0bc5d777a6238fbbfbe92beb9f65740ae954d28c1e2e93a998ecfc601d))
* save a summary written by hand after Clear when its messages are gone ([#1139](https://github.com/RustyTavern/RustyTavern/issues/1139)) ([f773efa](https://github.com/RustyTavern/RustyTavern/commit/f773efadf18028504a347d69f12f7deb71bf2a3ffc2badc3cd72750e62f23c13))
* stop a catch-up summary when Stop lands as a part ends ([#1036](https://github.com/RustyTavern/RustyTavern/issues/1036)) ([442f807](https://github.com/RustyTavern/RustyTavern/commit/442f8074a301127f039afc7325eedb14332fce539d79a0be297afdd007f69276))
* stop saying a finished summary part waits after it was reviewed ([#1046](https://github.com/RustyTavern/RustyTavern/issues/1046)) ([eaefecd](https://github.com/RustyTavern/RustyTavern/commit/eaefecdae242270beb869fe7f3a87b92f17fdf7282f1e4e073ed64fc5eaa667d))

#### Prompt

* stop telling a group character that they heard a whisper or were not spoken to ([#1152](https://github.com/RustyTavern/RustyTavern/issues/1152)) ([4ef3cd3](https://github.com/RustyTavern/RustyTavern/commit/4ef3cd3d0676ae25fd6dfd1dde5d48941e69a50df62721ba4575f98cc00e04a6))

#### Server

* answer an extension's own refusal as 422, not 502 ([#1237](https://github.com/RustyTavern/RustyTavern/issues/1237)) ([b23db55](https://github.com/RustyTavern/RustyTavern/commit/b23db55379bfde3cbdafc172e792b65086a74728e19ca4c2970a84c6b06886d8))

#### Settings

* count every quick press of a number on a slow connection ([#1018](https://github.com/RustyTavern/RustyTavern/issues/1018)) ([3952816](https://github.com/RustyTavern/RustyTavern/commit/39528169b7d1a3d1a103c293f07709f04615696747381cfca552def9d3c8352b))
* give a deleted regex script back to its own character on Undo ([#1057](https://github.com/RustyTavern/RustyTavern/issues/1057)) ([351311b](https://github.com/RustyTavern/RustyTavern/commit/351311b5c408e0c2bdf61aca46ca24f5aa2115d6ceefe8ee8c3cfedb3a38b727))
* keep a late save from showing on another character ([#1042](https://github.com/RustyTavern/RustyTavern/issues/1042)) ([c8fcacd](https://github.com/RustyTavern/RustyTavern/commit/c8fcacd3726df02daf05d07ed388d9b52e9f06f2688adcaac7fb9e82a77e2a37))
* reset every sampler when several are reset quickly ([#1058](https://github.com/RustyTavern/RustyTavern/issues/1058)) ([0f3c210](https://github.com/RustyTavern/RustyTavern/commit/0f3c210e74a9f3c655ba32612f192351a82d9f10769a0ebec86f8341dc6d01d6))
* say a failed settings save was not saved ([#1017](https://github.com/RustyTavern/RustyTavern/issues/1017)) ([24020b2](https://github.com/RustyTavern/RustyTavern/commit/24020b238499324770edab5ab4b9a7f20d8af8720c8c82e47b82182c5d22eb62))

#### Trackers

* fill in the names of who is in the chat, and read answers that leave out a level ([#1208](https://github.com/RustyTavern/RustyTavern/issues/1208)) ([f947be2](https://github.com/RustyTavern/RustyTavern/commit/f947be220b771c836ad90e820a8f580dedc199e5cb706df25a93f679ffb199a2))
* keep values changed by hand when a message is edited in an imported chat ([#1079](https://github.com/RustyTavern/RustyTavern/issues/1079)) ([b6a9e13](https://github.com/RustyTavern/RustyTavern/commit/b6a9e13aeeb76f187fb249a671c830173e3e6e9828c941cd5711aca725162ccd))
* read a message again in an imported chat when it was edited after its update ([#1047](https://github.com/RustyTavern/RustyTavern/issues/1047)) ([b004f60](https://github.com/RustyTavern/RustyTavern/commit/b004f60245024a533be5001cdc1ed2c8490a8947b7e22b20a408108c957e83b3))
* read messages of an imported chat that no model has read ([#1027](https://github.com/RustyTavern/RustyTavern/issues/1027)) ([f4ec157](https://github.com/RustyTavern/RustyTavern/commit/f4ec157aa1663c23df3c7abaf22cd5783557df974d9f09bf15459789ca1ce1c0))
* stop counting a message twice when it is updated again ([#1247](https://github.com/RustyTavern/RustyTavern/issues/1247)) ([6d2b9b0](https://github.com/RustyTavern/RustyTavern/commit/6d2b9b0b57bf2dd7cb8699c6f6c0705b86d8874d49720bf83c17ea10248343ac))

#### Web

* let the Remove button on a connection remove it ([#1092](https://github.com/RustyTavern/RustyTavern/issues/1092)) ([727afba](https://github.com/RustyTavern/RustyTavern/commit/727afbac4af26a42e120927d36bd059139298a1fb812b67a3e8fb6d53e2a8a87))
* show drawn icons instead of empty boxes for message actions and Thought ([#1236](https://github.com/RustyTavern/RustyTavern/issues/1236)) ([54f4410](https://github.com/RustyTavern/RustyTavern/commit/54f441016633e36a95836b1b01708b9666fff2e43d8ba2d95ecba36b8271dab0))
* show text completion presets in the chat connection dialog ([#1228](https://github.com/RustyTavern/RustyTavern/issues/1228)) ([6718693](https://github.com/RustyTavern/RustyTavern/commit/671869301e2748339f29e7818c38fc392b894ac688c09ebe4d21488243195be8))
* stop one character's card regex scripts showing on another ([#1080](https://github.com/RustyTavern/RustyTavern/issues/1080)) ([48d3ad4](https://github.com/RustyTavern/RustyTavern/commit/48d3ad44efd67487878cff170f0f2883d48e8286d4ea953bd917c540d9ce29ee))
* stop promising to resend changes that are not queued ([#1039](https://github.com/RustyTavern/RustyTavern/issues/1039)) ([f1a8cf4](https://github.com/RustyTavern/RustyTavern/commit/f1a8cf4fca441e3e7f0cafcbda28b919fac9c06a1957398691465fee974bfddc))

## [0.5.1] - 2026-12-31

### Bug Fixes

* bring 23 finished fixes for memory, trackers, settings and chat to 0.5.1 ([#1119](https://github.com/RustyTavern/RustyTavern/issues/1119)) ([fb585e8](https://github.com/RustyTavern/RustyTavern/commit/fb585e84fa082050d4f46942ee9006bb79562063476cb861a09bf93c86c7713f)), closes [#1012](https://github.com/RustyTavern/RustyTavern/issues/1012) [#926](https://github.com/RustyTavern/RustyTavern/issues/926) [#610](https://github.com/RustyTavern/RustyTavern/issues/610) [#896](https://github.com/RustyTavern/RustyTavern/issues/896) [#966](https://github.com/RustyTavern/RustyTavern/issues/966) [#967](https://github.com/RustyTavern/RustyTavern/issues/967) [#916](https://github.com/RustyTavern/RustyTavern/issues/916) [#912](https://github.com/RustyTavern/RustyTavern/issues/912) [#1016](https://github.com/RustyTavern/RustyTavern/issues/1016) [#959](https://github.com/RustyTavern/RustyTavern/issues/959) [#1024](https://github.com/RustyTavern/RustyTavern/issues/1024) [#1004](https://github.com/RustyTavern/RustyTavern/issues/1004) [#1020](https://github.com/RustyTavern/RustyTavern/issues/1020) [#1030](https://github.com/RustyTavern/RustyTavern/issues/1030) [#927](https://github.com/RustyTavern/RustyTavern/issues/927) [#1041](https://github.com/RustyTavern/RustyTavern/issues/1041) [#1043](https://github.com/RustyTavern/RustyTavern/issues/1043) [#1028](https://github.com/RustyTavern/RustyTavern/issues/1028) [#1019](https://github.com/RustyTavern/RustyTavern/issues/1019) [#1051](https://github.com/RustyTavern/RustyTavern/issues/1051) [#1071](https://github.com/RustyTavern/RustyTavern/issues/1071) [#1072](https://github.com/RustyTavern/RustyTavern/issues/1072) [#1052](https://github.com/RustyTavern/RustyTavern/issues/1052) [#1056](https://github.com/RustyTavern/RustyTavern/issues/1056) [#1022](https://github.com/RustyTavern/RustyTavern/issues/1022) [#1045](https://github.com/RustyTavern/RustyTavern/issues/1045) [#1061](https://github.com/RustyTavern/RustyTavern/issues/1061) [#1081](https://github.com/RustyTavern/RustyTavern/issues/1081) [#1003](https://github.com/RustyTavern/RustyTavern/issues/1003) [#1026](https://github.com/RustyTavern/RustyTavern/issues/1026) [#1032](https://github.com/RustyTavern/RustyTavern/issues/1032), references [#1018](https://github.com/RustyTavern/RustyTavern/issues/1018) [#1017](https://github.com/RustyTavern/RustyTavern/issues/1017) [#1025](https://github.com/RustyTavern/RustyTavern/issues/1025) [#1027](https://github.com/RustyTavern/RustyTavern/issues/1027) [#1023](https://github.com/RustyTavern/RustyTavern/issues/1023) [#1021](https://github.com/RustyTavern/RustyTavern/issues/1021) [#1036](https://github.com/RustyTavern/RustyTavern/issues/1036) [#1038](https://github.com/RustyTavern/RustyTavern/issues/1038) [#1039](https://github.com/RustyTavern/RustyTavern/issues/1039) [#1042](https://github.com/RustyTavern/RustyTavern/issues/1042) [#1047](https://github.com/RustyTavern/RustyTavern/issues/1047) [#1046](https://github.com/RustyTavern/RustyTavern/issues/1046) [#1044](https://github.com/RustyTavern/RustyTavern/issues/1044) [#1048](https://github.com/RustyTavern/RustyTavern/issues/1048) [#1058](https://github.com/RustyTavern/RustyTavern/issues/1058) [#1057](https://github.com/RustyTavern/RustyTavern/issues/1057) [#1062](https://github.com/RustyTavern/RustyTavern/issues/1062) [#1053](https://github.com/RustyTavern/RustyTavern/issues/1053) [#1064](https://github.com/RustyTavern/RustyTavern/issues/1064) [#1070](https://github.com/RustyTavern/RustyTavern/issues/1070) [#1076](https://github.com/RustyTavern/RustyTavern/issues/1076) [#1079](https://github.com/RustyTavern/RustyTavern/issues/1079) [#1080](https://github.com/RustyTavern/RustyTavern/issues/1080) [#1081](https://github.com/RustyTavern/RustyTavern/issues/1081) [#1115](https://github.com/RustyTavern/RustyTavern/issues/1115)
* end replies from Grok thinking models where your name starts ([#1038](https://github.com/RustyTavern/RustyTavern/issues/1038)) ([a5f71dc](https://github.com/RustyTavern/RustyTavern/commit/a5f71dc3815df5f15a0af9c0c2d530f6877fc84a87de32de0e2b877447ed2aff))

#### Chat

* end a reply whose start or end cannot be saved ([#1053](https://github.com/RustyTavern/RustyTavern/issues/1053)) ([7243510](https://github.com/RustyTavern/RustyTavern/commit/7243510a67f63f90a21f7d5c1219148733c862851399a4158286444fc26b295e))
* keep a connection working after a reply crashes ([#1025](https://github.com/RustyTavern/RustyTavern/issues/1025)) ([8e04c2e](https://github.com/RustyTavern/RustyTavern/commit/8e04c2e97328e117bfa70350eaa6b030d0edab4f67bfabe0823873f810ab3825))
* stop the error raised in the browser on every message send ([#1121](https://github.com/RustyTavern/RustyTavern/issues/1121)) ([ba7e4c4](https://github.com/RustyTavern/RustyTavern/commit/ba7e4c4699dcc377939fa0b530a433ae7c8403c62d28a2b937615f4489de1236))

#### Connections

* show the whole Add connection dialog in the Servo window ([#1098](https://github.com/RustyTavern/RustyTavern/issues/1098)) ([a8e0e14](https://github.com/RustyTavern/RustyTavern/commit/a8e0e14248403cb2b07cf8101fe4651282233bd8e67f54cc345d7d92f7f96c12))

#### Desktop

* close the window on Linux instead of leaving it blank or hiding the app for good ([#1100](https://github.com/RustyTavern/RustyTavern/issues/1100)) ([e89be54](https://github.com/RustyTavern/RustyTavern/commit/e89be544592e8d723a6a13ed96867e42ce89f90cb58f42663a8ae8e9dc0bef7f))
* start on ARM Linux without the Wayland library installed ([#1130](https://github.com/RustyTavern/RustyTavern/issues/1130)) ([d6753cc](https://github.com/RustyTavern/RustyTavern/commit/d6753cc3f9e88f482d9e2935fac69d6ffd67cbd4ebd8c3c9d26e3b0a9074a59c))
* start on Linux without WebKitGTK or GTK installed ([#1115](https://github.com/RustyTavern/RustyTavern/issues/1115)) ([233323c](https://github.com/RustyTavern/RustyTavern/commit/233323cf3abd877a98bea126f3247479e631e95ccdb536fa2ca0a0fd590013ea))
* stop the Servo window freezing when a file is picked to upload ([#1128](https://github.com/RustyTavern/RustyTavern/issues/1128)) ([a4850f3](https://github.com/RustyTavern/RustyTavern/commit/a4850f387c2eeb7f36b690f03ab2d523e679b11581d32efe31496101b43f5fea))

#### Memory

* keep the out of date mark when an outdated summary is updated ([#1023](https://github.com/RustyTavern/RustyTavern/issues/1023)) ([fde4425](https://github.com/RustyTavern/RustyTavern/commit/fde4425510acc80dcba1ba48f9d87d077c6620a733960ab932952109aa4c9889))
* mark a restored fact or combined memory out of date when its source changed since ([#1062](https://github.com/RustyTavern/RustyTavern/issues/1062)) ([b16ac6f](https://github.com/RustyTavern/RustyTavern/commit/b16ac6fca1a1ba22fac93efcb9892f8e7dc2a37b1b1606cf589e0b7853add8fb))
* mark a restored memory out of date when a message changed since ([#1044](https://github.com/RustyTavern/RustyTavern/issues/1044)) ([ddf3d0d](https://github.com/RustyTavern/RustyTavern/commit/ddf3d0da432729f1b8928c48351a3ffa9d379dbc9219b6033d386e3853e348a6))
* mark a restored memory out of date when it misses a message ([#1021](https://github.com/RustyTavern/RustyTavern/issues/1021)) ([ff47eb9](https://github.com/RustyTavern/RustyTavern/commit/ff47eb9e8f739098ab6f8d0f20c17abf619afd914b88b48e931e59f680b88ed8))
* mark a restored summary out of date when a message it covers changed since ([#1070](https://github.com/RustyTavern/RustyTavern/issues/1070)) ([1423381](https://github.com/RustyTavern/RustyTavern/commit/1423381f1b3e95e9e9a16eae35e46e38ec9cdc0e586706fd6a63f867f7cf8b7a))
* mark a restored summary out of date when it misses a message shown since ([#1064](https://github.com/RustyTavern/RustyTavern/issues/1064)) ([e866936](https://github.com/RustyTavern/RustyTavern/commit/e866936d9ca594af8ccc799e692baafe57b82ea6b47a36e118b1ff5b752666ed))
* mark a summary out of date when a reply it covers is continued, not when a regenerate gives no text ([#1076](https://github.com/RustyTavern/RustyTavern/issues/1076)) ([88a1350](https://github.com/RustyTavern/RustyTavern/commit/88a1350bf7361e8606e291d5c8fd3dbd7a8718ea7bae3fb590de1aadf0a89eba))
* save a summary by hand after its last message was deleted ([#1048](https://github.com/RustyTavern/RustyTavern/issues/1048)) ([6843474](https://github.com/RustyTavern/RustyTavern/commit/68434743f25e01b045177d7d6ee0c252baaffed40f181de80601500c0deae7d7))
* stop a catch-up summary when Stop lands as a part ends ([#1036](https://github.com/RustyTavern/RustyTavern/issues/1036)) ([6436fe7](https://github.com/RustyTavern/RustyTavern/commit/6436fe7a0c063d771e4a0e91e876253f2ce2dc8e0d65c283670977fe7990bd5c))
* stop saying a finished summary part waits after it was reviewed ([#1046](https://github.com/RustyTavern/RustyTavern/issues/1046)) ([859ceae](https://github.com/RustyTavern/RustyTavern/commit/859ceaeb7548d32589c76fb5292f32f24d223fa715a0ced8294f1c3b5d36b4e5))

#### Settings

* count every quick press of a number on a slow connection ([#1018](https://github.com/RustyTavern/RustyTavern/issues/1018)) ([ab93d51](https://github.com/RustyTavern/RustyTavern/commit/ab93d5131e34045ce54517cb3713b696e63105baaea8f75e9db379b2e7d8daee))
* give a deleted regex script back to its own character on Undo ([#1057](https://github.com/RustyTavern/RustyTavern/issues/1057)) ([d13919a](https://github.com/RustyTavern/RustyTavern/commit/d13919acdeb99e4866553535018208bdde9ad844436bdab09527086481bc1f21))
* keep a late save from showing on another character ([#1042](https://github.com/RustyTavern/RustyTavern/issues/1042)) ([734414f](https://github.com/RustyTavern/RustyTavern/commit/734414f4ecd9bf193f01dbdbecb52d9879e42a0e040557aa5555695458fee0b8))
* reset every sampler when several are reset quickly ([#1058](https://github.com/RustyTavern/RustyTavern/issues/1058)) ([2656c03](https://github.com/RustyTavern/RustyTavern/commit/2656c03d5da98206b633df4e57aab4d8f28e412fd30bb8b23cdb7c7a87c01ee8))
* say a failed settings save was not saved ([#1017](https://github.com/RustyTavern/RustyTavern/issues/1017)) ([6cdc9c3](https://github.com/RustyTavern/RustyTavern/commit/6cdc9c382c303cc27b8597177284955089f62baea155be4b21510cdd2978a85c))

#### Trackers

* keep values changed by hand when a message is edited in an imported chat ([#1079](https://github.com/RustyTavern/RustyTavern/issues/1079)) ([06eabd1](https://github.com/RustyTavern/RustyTavern/commit/06eabd16bcbc428f1f9382c5adca6996b6877f3d4b5b77618d94acdb0149469b))
* read a message again in an imported chat when it was edited after its update ([#1047](https://github.com/RustyTavern/RustyTavern/issues/1047)) ([4c2a936](https://github.com/RustyTavern/RustyTavern/commit/4c2a9366c083a7b6076ffccfdf17ab2e29de100fbdbeb40d46d5f7eb69f1c379))
* read messages of an imported chat that no model has read ([#1027](https://github.com/RustyTavern/RustyTavern/issues/1027)) ([c35dd35](https://github.com/RustyTavern/RustyTavern/commit/c35dd35a16e7eeed8709ed0320d56ae8e669f8355dc1d0838234f20965377bb8))

#### Web

* let the Remove button on a connection remove it ([#1099](https://github.com/RustyTavern/RustyTavern/issues/1099)) ([a0d499b](https://github.com/RustyTavern/RustyTavern/commit/a0d499b759bdd62a043ea1b50687df5cf79c11d6081e80dd0e5048c82930f1aa))
* stop one character's card regex scripts showing on another ([#1080](https://github.com/RustyTavern/RustyTavern/issues/1080)) ([54e856b](https://github.com/RustyTavern/RustyTavern/commit/54e856bec69d2cec795ddbe7af77f302f55438bb527ecde52b3ca56c17caf6d7))
* stop promising to resend changes that are not queued ([#1039](https://github.com/RustyTavern/RustyTavern/issues/1039)) ([8e2f209](https://github.com/RustyTavern/RustyTavern/commit/8e2f2094268c7b6b86c23dfdb01dc8a766b71bf4159ab3ed06e97fdcf0d98195))

## [0.5.0] - 2026-12-29

### Features

* **chat:** choose how many recent messages the summary leaves out ([#818](https://github.com/RustyTavern/RustyTavern/issues/818)) ([a54c4d9](https://github.com/RustyTavern/RustyTavern/commit/a54c4d911facb8e0fa5f4756c4387e5b47aecc94aac7be3add8695c8a7e1ab9d))
* **chat:** fix the grammar of a range of messages with /fix-grammar, and set how much a fix may change ([#1002](https://github.com/RustyTavern/RustyTavern/issues/1002)) ([8ce7c37](https://github.com/RustyTavern/RustyTavern/commit/8ce7c3767d8da2b8d9b4774711a691e2107170ea0938ea5e2301b5fa23e67706))
* **chat:** fix the grammar of replies without writing them again ([#986](https://github.com/RustyTavern/RustyTavern/issues/986)) ([8ddefda](https://github.com/RustyTavern/RustyTavern/commit/8ddefdaf0e5b10306db95cd8d9d8e42359368fdd29a3f0b938175496d00e4da0))
* **chat:** review a grammar fix that changed too much, then accept or reject it ([#992](https://github.com/RustyTavern/RustyTavern/issues/992)) ([1bed678](https://github.com/RustyTavern/RustyTavern/commit/1bed67813446eb9127bb94c2aa149f53dadcd2b99478da9f069793ee0249dc0a))
* **chat:** show a toast and a dot when a summary draft waits for review ([#825](https://github.com/RustyTavern/RustyTavern/issues/825)) ([03f3129](https://github.com/RustyTavern/RustyTavern/commit/03f3129a6af4c3630151eb0dc4360a617827781c55fd9c3c9bc19dc4a4b33913))
* **chat:** show the number in use in Try in this tab ([#945](https://github.com/RustyTavern/RustyTavern/issues/945)) ([a10e922](https://github.com/RustyTavern/RustyTavern/commit/a10e922a18681a8fea0966f6b26446b2b368377a3c1817c78dabbf72739c79b9))
* **extensions:** install extensions with a server part from the catalog or an address ([#842](https://github.com/RustyTavern/RustyTavern/issues/842)) ([f30b993](https://github.com/RustyTavern/RustyTavern/commit/f30b9931dff939a187621af68db236764312b03fc7a629ba2fb54373457a55fc))
* **extensions:** show what changed before updating an extension ([#971](https://github.com/RustyTavern/RustyTavern/issues/971)) ([bc46981](https://github.com/RustyTavern/RustyTavern/commit/bc469811cc7ec0657426674a9aec8bc8e93e786afcfff1726c25aa2fbdfddd61))
* **import:** turn MemoryBooks books from SillyTavern into memory books ([#859](https://github.com/RustyTavern/RustyTavern/issues/859)) ([5df692f](https://github.com/RustyTavern/RustyTavern/commit/5df692f97e9640ae496cdcb429a343c585fafe39c0028c260882e8f09b837006))
* **memory:** add a Memories panel to each chat and a memory books page ([#852](https://github.com/RustyTavern/RustyTavern/issues/852)) ([c791a66](https://github.com/RustyTavern/RustyTavern/commit/c791a6612e0b810a710bc1bd451454943796556e6af9b3c5fbba89323a34e999))
* **memory:** add memory books for chats, characters and groups ([#848](https://github.com/RustyTavern/RustyTavern/issues/848)) ([c0a563b](https://github.com/RustyTavern/RustyTavern/commit/c0a563bdb86935056879e01387900bec5a18bbcca6bcb56e4925fc66ab04b521))
* **memory:** combine several memories into one arc, and undo it ([#868](https://github.com/RustyTavern/RustyTavern/issues/868)) ([27c9cec](https://github.com/RustyTavern/RustyTavern/commit/27c9cecadd46c173c94d797a73bb0e284f80d48c57e2dca4c50d889a5b6015cf))
* **memory:** keep one entry about a topic and update it as the story goes on ([#871](https://github.com/RustyTavern/RustyTavern/issues/871)) ([2fa6bba](https://github.com/RustyTavern/RustyTavern/commit/2fa6bba59bac21ae18fdb8464a292d3c04129b1f81e1434ec7e88a952d5de72f))
* **memory:** keep the newest messages in the prompt when a summary or memory covers them ([#866](https://github.com/RustyTavern/RustyTavern/issues/866)) ([134c98c](https://github.com/RustyTavern/RustyTavern/commit/134c98c03c024ede78b933293b8ba6174fad1a05c517936fdfcfa47b4e9956d9))
* **memory:** keep track of the scene, outfits, stats and more in a chat ([#885](https://github.com/RustyTavern/RustyTavern/issues/885)) ([8daf626](https://github.com/RustyTavern/RustyTavern/commit/8daf62659cd6d6a111744c59f78d8e6bc6a800169c10683552635e4705502781))
* **memory:** remember facts and relationships of each character ([#872](https://github.com/RustyTavern/RustyTavern/issues/872)) ([d41de47](https://github.com/RustyTavern/RustyTavern/commit/d41de47c4d8ca46503d61f63d3a64f7008c9be870488607898175be0625a469d))
* **memory:** select messages and have the model write a memory of them ([#861](https://github.com/RustyTavern/RustyTavern/issues/861)) ([5e808e5](https://github.com/RustyTavern/RustyTavern/commit/5e808e5d6d2b37d2d5b5cf952cf7cde324fbb09d6f34c3a6319cf19d887b6f10))
* **memory:** set the summary settings for all chats, and override them in one ([#880](https://github.com/RustyTavern/RustyTavern/issues/880)) ([e9572a7](https://github.com/RustyTavern/RustyTavern/commit/e9572a7af45045c37523fad8a9e38b5d8d13d4341c43d4ebc244c5f4d7b91251))
* **memory:** set where a memory goes in the prompt ([#878](https://github.com/RustyTavern/RustyTavern/issues/878)) ([5973f9c](https://github.com/RustyTavern/RustyTavern/commit/5973f9cddc0665ff078b4aea89c107ac7f356a6bbc6b7060e715f83363ccbf02))
* **presets:** send the prompt entries of a chat completion preset to the model ([#858](https://github.com/RustyTavern/RustyTavern/issues/858)) ([f616162](https://github.com/RustyTavern/RustyTavern/commit/f616162212315520e5811d210e1ae3e760edfd8689f9ddf6870bb02bbcd19068))
* **prompt:** set the order of the prompt's parts, switch parts off and save it as a preset ([#911](https://github.com/RustyTavern/RustyTavern/issues/911)) ([4971a03](https://github.com/RustyTavern/RustyTavern/commit/4971a033148936eb49342cc9acd3c110ae1b5c00e0aef4591d60817bf198e9ea))
* **settings:** give Settings an index and a box that finds any setting ([#899](https://github.com/RustyTavern/RustyTavern/issues/899)) ([a0529c0](https://github.com/RustyTavern/RustyTavern/commit/a0529c098d784cf2fc3132adb5ad99dad382892aa1259f398c6038a2d599c08e))
* **settings:** one place each for reply settings, presets and the prompt ([#923](https://github.com/RustyTavern/RustyTavern/issues/923)) ([978bd40](https://github.com/RustyTavern/RustyTavern/commit/978bd40ee2a68d8806de25802fa53d50ed1a0e562925ccd4d3b260d54e8835df))
* **settings:** set how far back DRY looks for repeated phrases ([#997](https://github.com/RustyTavern/RustyTavern/issues/997)) ([d42f81f](https://github.com/RustyTavern/RustyTavern/commit/d42f81f49eb7a3fbf6725f36a8fe45fc6fc660cd026859f33f984fd851bab5c5))
* **settings:** set summaries, memories and trackers on one Long chats page ([#920](https://github.com/RustyTavern/RustyTavern/issues/920)) ([0b97517](https://github.com/RustyTavern/RustyTavern/commit/0b97517a53991f8c384388f11882b6bff66cd2fc130ad28ddb8b220b7b3c2616))
* **settings:** show what is in use and what you changed ([#930](https://github.com/RustyTavern/RustyTavern/issues/930)) ([99b39ac](https://github.com/RustyTavern/RustyTavern/commit/99b39ac0a3f5f0d8eaa43c4cd0afe9297454578d7a1c71f7e34d3fb20700e139))
* **summary:** open the summary and its draft full screen ([#941](https://github.com/RustyTavern/RustyTavern/issues/941)) ([6da0a94](https://github.com/RustyTavern/RustyTavern/commit/6da0a94074ac340c6aab2a9959cbc6be32b3dcb28e026a46444a58ce0cf24395))
* **world-info:** search lorebooks by name ([#925](https://github.com/RustyTavern/RustyTavern/issues/925)) ([5f2c737](https://github.com/RustyTavern/RustyTavern/commit/5f2c737e1613931f82dd16288b01aa2024fc636f1d74196ec12026dc515cc45d))

### Bug Fixes

* **chat:** keep the caret on its text in a message box that scrolls ([#950](https://github.com/RustyTavern/RustyTavern/issues/950)) ([2f0412b](https://github.com/RustyTavern/RustyTavern/commit/2f0412b3e0b3db236995bf5c787a3f1256b7c08848b5325083a2897e718733ea))
* **chat:** say when a summary draft waits, and keep automatic summaries from falling behind ([#817](https://github.com/RustyTavern/RustyTavern/issues/817)) ([39dd5b9](https://github.com/RustyTavern/RustyTavern/commit/39dd5b951c5971b9ff370649c377add2b34d265e332f3e0f7387fe67c662cfa8))
* **chat:** stop an open chat with a summary from reloading in a loop ([#932](https://github.com/RustyTavern/RustyTavern/issues/932)) ([f84c757](https://github.com/RustyTavern/RustyTavern/commit/f84c757c25bba8f4341c3a087911bac1b129835db569e004434efc60b20db028))
* **ci:** clear the clippy errors new in Rust 1.101 ([#934](https://github.com/RustyTavern/RustyTavern/issues/934)) ([d1e670a](https://github.com/RustyTavern/RustyTavern/commit/d1e670a174ef94d836bc306abf52255cde79a9baf074859feb43296976f70433))
* **ci:** keep the tested commit of a dry run until it finishes ([#811](https://github.com/RustyTavern/RustyTavern/issues/811)) ([2e4254c](https://github.com/RustyTavern/RustyTavern/commit/2e4254c916f9df71b840398d96d59c023f2bef6b9c021a5ea8eba87d38ca928e))
* **connections:** get replies from OpenAI models that refuse stop sequences ([#913](https://github.com/RustyTavern/RustyTavern/issues/913)) ([6d16e72](https://github.com/RustyTavern/RustyTavern/commit/6d16e723035c144961953620fad948cadff88e440eea027a465bb7891bd3c911))
* **copy:** keep the SillyTavern data of an imported memory in copies of a chat ([#909](https://github.com/RustyTavern/RustyTavern/issues/909)) ([0a599b5](https://github.com/RustyTavern/RustyTavern/commit/0a599b5f39692d52be664d14d8307e2fead631f6302691a7b3c3c15559f9b487))
* **copy:** let a combined memory replace its scenes when a chat is copied again ([#895](https://github.com/RustyTavern/RustyTavern/issues/895)) ([5c14b5a](https://github.com/RustyTavern/RustyTavern/commit/5c14b5a1872b3bc78099c3dfbd60b23fed75d1cbfddd4f42ff8e50162264a930))
* **desktop:** show one program to open in the release folder ([#775](https://github.com/RustyTavern/RustyTavern/issues/775)) ([5759c0b](https://github.com/RustyTavern/RustyTavern/commit/5759c0b7f42577a346bf3c71b510fb415b1c42e7320e0bac17bf8deb605c32f3))
* **e2e:** wait for the phone to reach the test model in the Android test ([#910](https://github.com/RustyTavern/RustyTavern/issues/910)) ([24d5b41](https://github.com/RustyTavern/RustyTavern/commit/24d5b416554e57596e2531e104ea9d3f21123eabbc6bbd185cc8ece9c32dd960))
* **engine:** a stop that arrives just as a job pauses now ends the job ([#915](https://github.com/RustyTavern/RustyTavern/issues/915)) ([6939e1b](https://github.com/RustyTavern/RustyTavern/commit/6939e1b0ff05f0cb107cec59f4a4b8568de6367b0f91f62d438b6e0be92d4a0d))
* **engine:** keep the newest message in the prompt when tool results are long ([#980](https://github.com/RustyTavern/RustyTavern/issues/980)) ([1aa301a](https://github.com/RustyTavern/RustyTavern/commit/1aa301a5e06e3adb19a77e0fff9bd0f4a95c76d9b111c0909dd1ea2dec326800))
* **engine:** stop a queued reply that starts just as Stop is pressed ([#956](https://github.com/RustyTavern/RustyTavern/issues/956)) ([ae90cf7](https://github.com/RustyTavern/RustyTavern/commit/ae90cf750c9d40919610b26c37804e778af7990deccf6056b135b84cd8c13b08))
* **extensions:** replies no longer miss WTracker data after a sent message ([#837](https://github.com/RustyTavern/RustyTavern/issues/837)) ([e4b2d3b](https://github.com/RustyTavern/RustyTavern/commit/e4b2d3b8293518c0c08b00efcaed0d2a3187b77a5de3888c3ec8d066d8233514))
* **extensions:** saving a card creator draft again updates its character ([#944](https://github.com/RustyTavern/RustyTavern/issues/944)) ([a66bb06](https://github.com/RustyTavern/RustyTavern/commit/a66bb066cd98de6444687a982f8305e29a08ea15fbdcbc7f0024754687883c10))
* **extensions:** Stop in the card creator works right after Write the card ([#838](https://github.com/RustyTavern/RustyTavern/issues/838)) ([4ffd067](https://github.com/RustyTavern/RustyTavern/commit/4ffd06773232a6de6c3a1e4b9c306c832f7788a98be5d93e5dc30b8b471ded05))
* **generation:** never save KoboldCpp's previous reply as a new one ([#768](https://github.com/RustyTavern/RustyTavern/issues/768)) ([dabaab4](https://github.com/RustyTavern/RustyTavern/commit/dabaab46f3b3aec7e7159905c028ce16c2752a648ce669d7a9f9c2c73d52b6d3))
* **gen:** keep thinking from local models out of the reply ([#979](https://github.com/RustyTavern/RustyTavern/issues/979)) ([50047a9](https://github.com/RustyTavern/RustyTavern/commit/50047a9937b8ced81e0554a888716beb5366bbc329414fc4630e684439701c88))
* **gen:** say a refused certificate is not trusted ([#970](https://github.com/RustyTavern/RustyTavern/issues/970)) ([7ddd121](https://github.com/RustyTavern/RustyTavern/commit/7ddd1216146463a6494148a2253fa2860ca6ae2658a7b5bfbc3c3f72cd72e126))
* **interop:** keep imported message fields in SillyTavern exports ([#957](https://github.com/RustyTavern/RustyTavern/issues/957)) ([4e53acb](https://github.com/RustyTavern/RustyTavern/commit/4e53acbb67636c03cdd0c6f3c9f93f51f94a5e73f012fc4ecd386275bff58a2b))
* **jsonl:** long chat titles no longer stop the JSONL file from being written ([#973](https://github.com/RustyTavern/RustyTavern/issues/973)) ([8e5e894](https://github.com/RustyTavern/RustyTavern/commit/8e5e894a3d37348ef388ca9a062c5c64a22763efeb4ab08c40233dfbe4832dff))
* keep the cursor in the message box when switching tabs by keyboard ([#1007](https://github.com/RustyTavern/RustyTavern/issues/1007)) ([82632fd](https://github.com/RustyTavern/RustyTavern/commit/82632fde55720a3dd1c2fdba58058ff7bc9245b9fa2c01daa81a68e5ebd6bed6))
* mark memories and summaries out of date when a hidden message is shown again ([#962](https://github.com/RustyTavern/RustyTavern/issues/962)) ([1fe9bb6](https://github.com/RustyTavern/RustyTavern/commit/1fe9bb64513e562d1ae3513d7f58dafa48f016fa272f7b0364ef5a5092c5e349))
* **memory:** a combined memory takes the memories it was made from along to another book ([#928](https://github.com/RustyTavern/RustyTavern/issues/928)) ([12841b4](https://github.com/RustyTavern/RustyTavern/commit/12841b4c78bb0ec9fa8fe3d913cc1c673c10ea9f7398e166e7e84f7831bde110))
* **memory:** a combined memory with no room in the budget gives way to the memories it was made from ([#931](https://github.com/RustyTavern/RustyTavern/issues/931)) ([c909c4d](https://github.com/RustyTavern/RustyTavern/commit/c909c4df86f843e8192c5c4b8f27c6d6f91146f2dd5514bb0786a3aab4be3639))
* **memory:** keep the SillyTavern data of an imported memory when it changes ([#887](https://github.com/RustyTavern/RustyTavern/issues/887)) ([4231313](https://github.com/RustyTavern/RustyTavern/commit/4231313d2f0604f3c53df240cbe4e0e70dbfa5af8a1bd1d2012024d9a6476369))
* **memory:** mark a summary the length limit cut off and never save it without review ([#1000](https://github.com/RustyTavern/RustyTavern/issues/1000)) ([46d4f28](https://github.com/RustyTavern/RustyTavern/commit/46d4f28ec91bfc04e993201e5e68a27cda8e73bf47514400facc38f5be8e91f4))
* **presets:** use the temperature, context size and reply length of an imported preset ([#879](https://github.com/RustyTavern/RustyTavern/issues/879)) ([363f3b8](https://github.com/RustyTavern/RustyTavern/commit/363f3b8cb55fdce1068e5d24ba66223702a76cac71368e2260e286bd4f0a16f4))
* **prompt:** fill in the {{trim}} macro instead of sending it to the model ([#955](https://github.com/RustyTavern/RustyTavern/issues/955)) ([9594e7a](https://github.com/RustyTavern/RustyTavern/commit/9594e7a67cb83eae2207ffae5e97b208c4bf1772db8b97ade955a9fd2e610b41))
* quit at once while the app is open in a browser or on a phone ([#964](https://github.com/RustyTavern/RustyTavern/issues/964)) ([1aaa8c2](https://github.com/RustyTavern/RustyTavern/commit/1aaa8c2d68184ce998f7cced163cf6e968aecd31ab26ac01c68d9f7a60532c5b))
* **server:** docker stop now shuts the server down cleanly ([#976](https://github.com/RustyTavern/RustyTavern/issues/976)) ([4566338](https://github.com/RustyTavern/RustyTavern/commit/4566338740409527247d2acd7cb533b3be9c29fd934ba999308254c895581e82))
* **server:** keep non-ASCII character names in export file names ([#974](https://github.com/RustyTavern/RustyTavern/issues/974)) ([112aaac](https://github.com/RustyTavern/RustyTavern/commit/112aaac341bf976cf3bb898a7aa93cb708bb15af5b97a37e18bc38e381492d29))
* **settings:** keep a setting cleared in another tab cleared after a late save answer ([#951](https://github.com/RustyTavern/RustyTavern/issues/951)) ([7cd2764](https://github.com/RustyTavern/RustyTavern/commit/7cd27641a52784e6a1cc8b98ac5912a341dfa159b3a1db38e0e0182648fa05f6))
* **settings:** keep changes from other tabs when a save or load answers late ([#960](https://github.com/RustyTavern/RustyTavern/issues/960)) ([c3c5015](https://github.com/RustyTavern/RustyTavern/commit/c3c5015bea89b5f9dfa332c4f974ef87725d7e4e8c22a42cf7955113172c22d4))
* **summary:** mark a summary out of date when its messages changed before the draft was accepted ([#981](https://github.com/RustyTavern/RustyTavern/issues/981)) ([0c35ccf](https://github.com/RustyTavern/RustyTavern/commit/0c35ccf75613ea4c844befa1e6066318e30cb24651ea1fd0e516a1336824f4eb))
* **summary:** say so when the model writes no summary ([#823](https://github.com/RustyTavern/RustyTavern/issues/823)) ([f3353af](https://github.com/RustyTavern/RustyTavern/commit/f3353af4a28fd86ff594bff2d6414f1808358bd5629c4803490f9a30ac00c612))
* **ui:** keep the expand button clear of text box scrollbars ([#795](https://github.com/RustyTavern/RustyTavern/issues/795)) ([2dff44f](https://github.com/RustyTavern/RustyTavern/commit/2dff44f0c5cea1d26f4286841268c31faf8217e127584a832861ec2bc9867324))
* **web:** badge only the messages the chat summary covers ([#816](https://github.com/RustyTavern/RustyTavern/issues/816)) ([0a8801a](https://github.com/RustyTavern/RustyTavern/commit/0a8801acdd3460c9a25294a91a48fc12f9fc7a0ebd96d1e48425f9e88b645c76))
* **web:** build config loads with the native Vite config loader ([#972](https://github.com/RustyTavern/RustyTavern/issues/972)) ([db74a23](https://github.com/RustyTavern/RustyTavern/commit/db74a236bb3811b73b49a3781f2cdeccb6af09439d7fed604411ffaabba7d4ed))
* **web:** fix four small layout slips ([#786](https://github.com/RustyTavern/RustyTavern/issues/786)) ([f476445](https://github.com/RustyTavern/RustyTavern/commit/f476445937eef83a60b40d800df042dfa5898a7deea9a12e4e3d55c7f26a3c2a))
* **web:** ignore file drops on tabs ([#975](https://github.com/RustyTavern/RustyTavern/issues/975)) ([2a0ba46](https://github.com/RustyTavern/RustyTavern/commit/2a0ba46dcd3818b692e4d4ac04c3851153848358d31b6d4802b0c8f65532bc0b))
* **web:** keep every quick change to one setting ([#978](https://github.com/RustyTavern/RustyTavern/issues/978)) ([0c3c1b3](https://github.com/RustyTavern/RustyTavern/commit/0c3c1b309ff588d757a37250b1f64b4471f41e1d21f1bf7daff52880ad3cea97))
* **web:** keep focus in the message box after Send and tab switch ([#744](https://github.com/RustyTavern/RustyTavern/issues/744)) ([284ce28](https://github.com/RustyTavern/RustyTavern/commit/284ce2894a955d10145cf1a7e1d864f1be17b27b5ae7c3fb41a1a48e4f1fcef8))
* **web:** keep focus inside open dialogs ([#783](https://github.com/RustyTavern/RustyTavern/issues/783)) ([31832d7](https://github.com/RustyTavern/RustyTavern/commit/31832d7d85c804a5256e945c2bc50c2430555c65089d29c44df90d4eeefdd486))
* **web:** keep scroll place when a layout change beats the scroll event ([#839](https://github.com/RustyTavern/RustyTavern/issues/839)) ([8c45b1d](https://github.com/RustyTavern/RustyTavern/commit/8c45b1de270474d73cce0ea7316c0ae01928419f7e0f39ccc86c4bc13b2bd0c8))
* **web:** shorten the per-chat reset button to Reset ([#940](https://github.com/RustyTavern/RustyTavern/issues/940)) ([8448e23](https://github.com/RustyTavern/RustyTavern/commit/8448e2328342d192bc0e347178dd7945faa054a4eee06964d14ac0183fa71e2f))
* **web:** space the card link box away from the tag chips ([#791](https://github.com/RustyTavern/RustyTavern/issues/791)) ([06b6737](https://github.com/RustyTavern/RustyTavern/commit/06b6737fa1b5c59ad8fcc97fdbf3d67ca8ba2b0a89455d245ca5dd4b021a2932))
* **web:** stop the false "changed in another tab" message when two windows open together ([#785](https://github.com/RustyTavern/RustyTavern/issues/785)) ([ef417c0](https://github.com/RustyTavern/RustyTavern/commit/ef417c0e952f7775faaa3a20774803d9de31461e8ba57189de02639bfe5ab71c))
* **web:** style text inputs that have no type attribute ([#784](https://github.com/RustyTavern/RustyTavern/issues/784)) ([f198368](https://github.com/RustyTavern/RustyTavern/commit/f198368e47e1f03fbed838f4ce1d888efaf5c0324e9273c32e17f77f1c3a1823))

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
