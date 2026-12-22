// SPDX-License-Identifier: AGPL-3.0-or-later

//! Keeps `web/src/lib/api/types.gen.ts` in step with [`crate::api`].
//!
//! The test fails when the file is out of date. To regenerate it, run
//! `RT_BLESS=1 cargo test -p rt-client typescript`.

use std::path::PathBuf;

use ts_rs::{Config, TS};

use crate::api::*;
use crate::tabs::{Pane, TabSet, TabTarget};

macro_rules! decls {
    ($cfg:expr; $($t:ty),* $(,)?) => {
        vec![$(<$t as TS>::decl($cfg)),*]
    };
}

fn render() -> String {
    // Ids and revisions fit in a JavaScript number (2^53).
    let cfg = Config::new().with_large_int("number");
    let decls = decls![&cfg;
        ErrorCode, Outcome, ApiErrorBody, Login, Me,
        Event, Since,
        Entry, ScopeView, Resolved, SettingChange, SetSettings, SetResult, SettingEvent,
        QuickReply, ImportQuickReplies, QuickRepliesImported,
        RegexScript, RegexSkipped, RegexTest, RegexTestResult, ImportRegex, RegexImported, CardRegexScript, CardRegexScripts, AllowCardRegex,
        ThemeBase, Theme, ImportTheme, ThemeImported,
        TrashKind, TrashItem, TrashTarget,
        Approval, ApproveEndpoint, RevokeEndpoint,
        Device, NetKind, ReachAddress, Reach, DeviceList, PairingCode, ClaimPairing, RevokeDevice, DeviceEvent,
        ChatKind, ChatSummary, Member, MemberHistory, AuthorKind, MessageStatus, PartKind, Part, Message,
        ChatView, TreeNode, Created, Changed, CreateChat, RenameChat, SendAs, SendMessage, Attachment,
        DeleteItem, DeleteMessages, RestoreMessages, MoveHead, EditMessage, SwipeOp, AddSwipe,
        ChatChange, ChatEventPayload, CreateGroup, MemberOp, Rev, CharacterEntry, TagKind, TagInfo, CharacterList, SetFavorite, FollowPolicy, SetFollowPolicy, PinMember, SourceInfo, ImportUrl, ImportedByUrl, SourceLookup, UpdateCheck, FieldUpdate, FieldChange, RemoteUpdate, RemoteUpdateView, AcceptUpdate, DismissUpdate, PendingUpdate, SetWatch, InboxItem, InboxList, InboxToken, CharacterEvent, TagEvent, VersionInfo, CharacterView, EditCharacter, NewCharacter, RestoreVersion, CharacterCreated, NewTag, UpdateTag, AssignTag, GenerateKind, GenerateRequest, GenerationStatus,
        Generation, GenerationOp, GenerationEvent, GenerationText, CancelGeneration,
        MoveGeneration, BackendKind, Caps, Connection, LockSource, NamedRef, ConnectionChoice, PresetChoice, ChatConnection, ProbeConnection, Probed, CreateConnection, UpdateConnection, PreviewRequest, Segment, PromptMessage, PromptRole, PromptPreview, LeftOut, LoreWhy, LoreUse, MessageLore, MessageVersion, VersionKind, MessageVersions, RestoreMessageVersion, SegmentChange, SegmentDiff, SentSummary, SentRequest,
        SummarySource, StoredSummary, SummaryState, SummaryVersion, SaveSummary, ClearSummary, RestoreSummary, SummaryEvent, SummaryPosition,
        GenerateSummary, SummaryDraft, EditSummaryDraft, AcceptSummaryDraft, DiscardSummaryDraft, DraftStatus, SummaryCatchUp, AutoFinish,
        Typing,
        TabTarget, Pane, TabSet,
    ];
    let mut out = String::from(
        "// SPDX-License-Identifier: AGPL-3.0-or-later\n\
         // Generated from crates/rt-client/src/api.rs. Do not edit by hand:\n\
         // run `RT_BLESS=1 cargo test -p rt-client typescript` instead.\n\n\
         export type Scope = string;\n",
    );
    for d in decls {
        out.push('\n');
        out.push_str("export ");
        out.push_str(&d);
        out.push('\n');
    }
    out
}

#[test]
fn typescript_types_are_current() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../web/src/lib/api/types.gen.ts");
    let want = render();
    if std::env::var_os("RT_BLESS").is_some() {
        std::fs::write(&path, &want).expect("write types.gen.ts");
        return;
    }
    let have = std::fs::read_to_string(&path)
        .unwrap_or_default()
        .replace("\r\n", "\n");
    assert!(
        have == want,
        "web/src/lib/api/types.gen.ts is out of date; run `RT_BLESS=1 cargo test -p rt-client typescript`"
    );
}
