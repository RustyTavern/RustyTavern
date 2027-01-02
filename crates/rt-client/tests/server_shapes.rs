// SPDX-License-Identifier: AGPL-3.0-or-later

//! The client types must parse what the server sends. These build the
//! server's own response structs and read them back as client types, so a
//! field renamed on one side fails here instead of in the browser.

use rt_client::api;
use rt_store::conversation::{ChatSummary, ChatView, MemberView, MessageView, PartView};
use serde::Serialize;
use serde::de::DeserializeOwned;

fn round_trip<S: Serialize, C: DeserializeOwned>(server: &S) -> C {
    let json = serde_json::to_value(server).expect("server type serializes");
    serde_json::from_value(json).expect("client type parses the server's JSON")
}

fn message() -> MessageView {
    MessageView {
        id: 7,
        chat_id: 1,
        parent_id: Some(6),
        author_kind: "character".into(),
        author_id: Some(3),
        author_name: "Ava".into(),
        hidden: false,
        heard_by: vec![3],
        status: "complete".into(),
        active_swipe: 1,
        swipe_count: 2,
        parts: vec![
            PartView {
                kind: "reasoning",
                content: "think".into(),
            },
            PartView {
                kind: "text",
                content: "hello".into(),
            },
        ],
        rev: 4,
        created_at: 100,
        extra: Some(serde_json::json!({ "gen": 1 })),
        siblings: 2,
        sibling_index: 0,
        lore_count: Some(1),
        version_count: Some(2),
        trashed: false,
    }
}

#[test]
fn lore_use_parses() {
    use rt_store::lore_uses::{LoreUse, LoreWhy, SwipeLore};
    let server = SwipeLore {
        recorded: true,
        entries: vec![LoreUse {
            book: "Atlas".into(),
            book_id: Some(4),
            character_id: None,
            memory_id: None,
            entry: "Harbor".into(),
            entry_id: "0".into(),
            why: LoreWhy::Recursion,
            key: Some("salt".into()),
            via: Some("Atlas: Trade".into()),
        }],
    };
    let client: api::MessageLore = round_trip(&server);
    assert_eq!(client.entries[0].why, api::LoreWhy::Recursion);
    assert_eq!(client.entries[0].book_id, Some(4));
    let m: api::Message = round_trip(&message());
    assert_eq!(m.lore_count, Some(1));
    assert_eq!(m.version_count, Some(2));
}

#[test]
fn history_and_search_pages_parse() {
    use rt_store::conversation::HistoryPage;
    use rt_store::search::{Hit, SearchPage};
    let mut trashed = message();
    trashed.trashed = true;
    let page: api::HistoryPage = round_trip(&HistoryPage {
        messages: vec![message(), trashed],
        prev: Some(7),
        next: None,
        rev: 9,
    });
    assert!(!page.messages[0].trashed);
    assert!(page.messages[1].trashed);
    assert_eq!((page.prev, page.next, page.rev), (Some(7), None, 9));

    let found: api::SearchPage = round_trip(&SearchPage {
        results: vec![Hit {
            chat_id: 1,
            chat_title: "t".into(),
            message_id: 7,
            swipe_index: 0,
            active: true,
            author_kind: "user".into(),
            author_name: "Ava".into(),
            created_at: 100,
            snippet: "hello".into(),
            trashed: false,
            score: None,
        }],
        next_offset: Some(30),
    });
    assert_eq!(found.results[0].message_id, 7);
    assert_eq!(found.next_offset, Some(30));
}

#[test]
fn message_versions_parse() {
    use rt_store::message_versions::{SwipeVersions, Version};
    let server = SwipeVersions {
        swipe: 1,
        versions: vec![Version {
            id: 3,
            kind: "reasoning".into(),
            content: "old".into(),
            replaced_at: 50,
        }],
    };
    let client: api::MessageVersions = round_trip(&server);
    assert_eq!(client.versions[0].kind, api::VersionKind::Reasoning);
    assert_eq!(client.swipe, 1);
}

#[test]
fn swipe_overview_and_removal_parse() {
    use rt_store::conversation::{Changed, Removed, RemovedSwipe, SwipeItem, SwipeList};
    let list: api::SwipeList = round_trip(&SwipeList {
        rev: 4,
        active: 0,
        swipes: vec![SwipeItem {
            index: 0,
            preview: "one".into(),
            truncated: true,
            images: 1,
        }],
        removed: vec![RemovedSwipe {
            id: 9,
            preview: "two".into(),
            removed_at: 50,
        }],
    });
    assert_eq!(list.removed[0].id, 9);
    let gone: api::SwipesRemoved = round_trip(&Removed {
        changed: Changed {
            chat_rev: 7,
            message: message(),
        },
        removed: vec![9],
    });
    assert_eq!((gone.chat_rev, gone.removed), (7, vec![9]));
}

#[test]
fn message_and_chat_views_parse() {
    let m: api::Message = round_trip(&message());
    assert_eq!(m.author_kind, api::AuthorKind::Character);
    assert_eq!(m.parts[0].kind, api::PartKind::Reasoning);
    let view = ChatView {
        id: 1,
        kind: "solo".into(),
        group_id: None,
        title: "t".into(),
        rev: 9,
        head_message_id: Some(7),
        created_at: 1,
        updated_at: 2,
        members: vec![MemberView {
            character_id: 3,
            card_version_id: Some(1),
            current_version_id: Some(2),
            name: "Ava".into(),
            position: 0,
            muted: false,
            include_card: true,
            talk_weight: 1.0,
            history: rt_core::knowledge::History::Summary,
            joined_at_message_id: None,
            left_at_message_id: None,
        }],
        user_name: "Rin".into(),
        messages: vec![message()],
        has_more: true,
    };
    let v: api::ChatView = round_trip(&view);
    assert!(v.has_more);
    assert_eq!(v.members[0].name, "Ava");
    assert_eq!(v.members[0].history, api::MemberHistory::Summary);
    let s: api::ChatSummary = round_trip(&ChatSummary {
        id: 1,
        kind: "group".into(),
        group_id: Some(2),
        title: "t".into(),
        rev: 1,
        created_at: 1,
        updated_at: 1,
        members: vec!["Ava".into()],
        member_ids: vec![1],
        message_count: 3,
        last_preview: None,
    });
    assert_eq!(s.kind, api::ChatKind::Group);
}

#[test]
fn chat_index_parses() {
    use rt_store::chat_shelves::{Index, IndexChat, Place, Shelf};
    let shelf = |id| Shelf {
        id,
        name: "Shelf".into(),
        rev: 2,
    };
    let index: api::ChatIndex = round_trip(&Index {
        chats: vec![IndexChat {
            id: 1,
            kind: "solo".into(),
            title: "t".into(),
            rev: 5,
            updated_at: 9,
            member_ids: vec![3],
            message_count: 4,
            last_preview: Some("hi".into()),
            place_rev: 1,
            folder_id: Some(7),
            collection_ids: vec![8],
        }],
        names: [(3, "Ava".to_string())].into(),
        folders: vec![shelf(7)],
        collections: vec![shelf(8)],
    });
    assert_eq!(index.names[&3], "Ava");
    assert_eq!(index.chats[0].folder_id, Some(7));
    let place: api::ChatPlace = round_trip(&Place {
        chat_id: 1,
        place_rev: 2,
        folder_id: None,
        collection_ids: vec![8],
    });
    assert_eq!(place.collection_ids, [8]);
}

#[test]
fn character_shelves_parse() {
    use rt_store::character_shelves::{CharacterPlace, CharacterShelves, Note};
    let shelves: api::CharacterShelves = round_trip(&CharacterShelves {
        collections: vec![rt_store::chat_shelves::Shelf {
            id: 7,
            name: "Sea".into(),
            rev: 2,
        }],
        places: vec![CharacterPlace {
            character_id: 3,
            place_rev: 4,
            collection_ids: vec![7],
        }],
    });
    assert_eq!(shelves.places[0].collection_ids, [7]);
    let note: api::CharacterNote = round_trip(&Note {
        text: "hi".into(),
        rev: 1,
    });
    assert_eq!(note.text, "hi");
}

#[test]
fn trash_kinds_match() {
    for kind in rt_store::trash::Kind::ALL {
        let _: api::TrashKind = round_trip(&kind);
    }
}

#[test]
fn generation_view_parses() {
    use rt_store::generations::{GenKind, GenView};
    let g = GenView {
        id: 1,
        chat_id: Some(2),
        message_id: Some(3),
        swipe_index: Some(0),
        connection_id: 4,
        kind: GenKind::Swipe,
        status: "running".into(),
        priority: 0,
        position: 1.5,
        request: serde_json::json!({}),
        prefix: String::new(),
        output: "hi".into(),
        error: None,
        prompt_tokens: Some(10),
        rev: 2,
        created_at: 1,
        started_at: Some(2),
        finished_at: None,
        summary_to: None,
        summary_left: None,
        summary_rev: None,
        draft: None,
        auto_finish: Some(rt_store::generations::AutoFinish {
            budget: 40,
            tokens: 6,
            finish: "sentence".into(),
        }),
        instruction: Some("Be brief.".into()),
        revised_swipe: Some(0),
        catch_up: None,
        owner: "core:chat".into(),
        label: String::new(),
        used_at: None,
        progress: Some(rt_store::generations::Progress {
            queue_position: 3,
            wait_seconds: 40,
            loading: Some("big.gguf".into()),
        }),
        starting: true,
        character_id: None,
        repair: Some(rt_store::generations::RepairView {
            message_id: 3,
            changed: Some(true),
            held: false,
        }),
        cut: false,
        detail: serde_json::Value::Null,
        user_id: 1,
    };
    let c: api::Generation = round_trip(&g);
    assert_eq!(c.status, api::GenerationStatus::Running);
    assert_eq!(c.kind, api::GenerateKind::Swipe);
    assert_eq!(c.auto_finish.map(|a| a.finish), Some("sentence".into()));
    assert_eq!(c.instruction.as_deref(), Some("Be brief."));
    assert_eq!(c.revised_swipe, Some(0));
    assert_eq!(
        c.repair.map(|r| (r.message_id, r.changed)),
        Some((3, Some(true)))
    );
    assert_eq!(c.progress.map(|p| p.queue_position), Some(3));
    assert!(c.starting);
    let s = GenView {
        kind: GenKind::Summary,
        message_id: None,
        swipe_index: None,
        summary_to: Some(7),
        summary_left: Some(2),
        summary_rev: Some(1),
        draft: Some(rt_store::generations::Draft::Open),
        catch_up: Some(rt_store::generations::CatchUp {
            chunk: 2,
            done: 5,
            total: 9,
        }),
        cut: true,
        ..g
    };
    let c: api::Generation = round_trip(&s);
    assert_eq!(c.kind, api::GenerateKind::Summary);
    assert_eq!(c.draft, Some(api::DraftStatus::Open));
    assert_eq!((c.summary_to, c.summary_left), (Some(7), Some(2)));
    assert!(c.cut);
    let p = c.catch_up.unwrap();
    assert_eq!((p.chunk, p.done, p.total), (2, 5, 9));
}

#[test]
fn mcp_servers_and_skills_parse() {
    use rt_store::mcp_servers::ServerView;
    let s: api::McpServer = round_trip(&ServerView {
        id: 1,
        name: "Files".into(),
        url: None,
        command: Some("npx".into()),
        args: vec!["-y".into()],
        env: vec!["TOKEN".into()],
        has_key: false,
        enabled: true,
        tools: 4,
        checked_at: 5,
        rev: 6,
    });
    assert_eq!(s.tools, 4);
    let k: api::Skill = round_trip(&rt_store::skills::Skill {
        id: 1,
        name: "haiku".into(),
        description: "Short poems.".into(),
        enabled: true,
        files: vec!["SKILL.md".into()],
        rev: 1,
    });
    assert!(k.enabled);
}

#[test]
fn tools_parse() {
    let t: api::Tool = round_trip(&rt_ext::tools::Listed {
        name: "roll_dice".into(),
        label: "Roll dice".into(),
        description: "Rolls dice.".into(),
        permission: rt_ext::tools::Permission::Ask,
        server: Some(3),
        question: false,
    });
    let _: api::ToolQuestion = round_trip(&rt_store::generations::Question {
        text: "Which door?".into(),
        choices: vec!["Left".into()],
    });
    assert_eq!(t.permission, api::ToolPermission::Ask);
    assert_eq!(t.server, Some(3));
    for s in [
        "asking",
        "allowed",
        "refused",
        "running",
        "done",
        "failed",
        "may_have_run",
    ] {
        let ours: rt_store::generations::StepState = serde_json::from_value(s.into()).unwrap();
        let _: api::ToolCallState = round_trip(&ours);
    }
}

#[test]
fn connection_view_parses() {
    let caps = rt_gen::Caps {
        kind: rt_gen::Kind::Koboldcpp,
        model: Some("m".into()),
        version: None,
        context_length: Some(8192),
        can_stream: true,
        can_abort: true,
        can_count_tokens: true,
        parallel: 1,
        max_context_length: Some(32768),
        models: vec!["a".into(), "b".into()],
        vision: true,
        tools: true,
        service: Some(rt_gen::Service::Vllm),
        admin: Some(rt_gen::Admin::On),
        router: false,
        max_loaded: None,
        missing: false,
    };
    let v = rt_store::connections::ConnectionView {
        id: 1,
        server_id: 1,
        name: "k".into(),
        kind: "koboldcpp".into(),
        base_url: "http://127.0.0.1:5001".into(),
        caps: serde_json::to_value(&caps).unwrap(),
        probed_at: 1,
        rev: 1,
        created_at: 1,
        updated_at: 1,
        has_key: true,
        has_admin_password: true,
        load_model: Some("b".into()),
    };
    let c: api::Connection = round_trip(&v);
    assert!(c.has_key && c.has_admin_password);
    assert_eq!(c.load_model.as_deref(), Some("b"));
    assert_eq!(c.caps.admin, Some(api::BackendAdmin::On));
    assert_eq!(c.caps.context_length, Some(8192));
    assert_eq!(c.caps.models, ["a", "b"]);
}

#[test]
fn prompt_segment_parses() {
    let s = rt_prompt::Segment {
        role: rt_prompt::Role::System,
        source: "system".into(),
        text: "hi".into(),
        tokens: 1,
    };
    let c: api::Segment = round_trip(&s);
    assert_eq!(c.source, "system");
}

#[test]
fn character_list_parses() {
    let e = rt_store::library::ListEntry {
        id: 1,
        name: "Ava".into(),
        creator: None,
        image: Some("ab".into()),
        animated: false,
        favorite: true,
        tags: vec![2],
        chats: 3,
        last_chat_at: None,
        created_at: 1,
        updated_at: 1,
        rev: 1,
    };
    let c: api::CharacterEntry = round_trip(&e);
    assert!(c.favorite);
    let t = rt_store::library::TagView {
        id: 2,
        name: "fantasy".into(),
        kind: "folder".into(),
        color: None,
        color2: None,
        rev: 1,
        review: Some("pending".into()),
    };
    let c: api::TagInfo = round_trip(&t);
    assert_eq!(c.kind, api::TagKind::Folder);
}

#[test]
fn character_view_parses() {
    let mut fields = serde_json::Map::new();
    fields.insert("name".into(), "Ava".into());
    let v = rt_store::library::CharacterView {
        id: 1,
        rev: 2,
        favorite: false,
        version_id: 3,
        spec: "chara_card_v2".into(),
        image: None,
        animated: false,
        fields,
        tags: vec![],
        versions: vec![rt_store::library::VersionInfo {
            id: 3,
            name: "Ava".into(),
            image: None,
            reason: "import".into(),
            created_at: 1,
        }],
        follow_policy: Some("latest".into()),
        source: Some(rt_store::sources::SourceView {
            kind: "chub".into(),
            remote_id: "ann/cat".into(),
            url: "https://chub.ai/characters/ann/cat".into(),
            last_checked: Some(1),
            check_interval: None,
            watch: None,
            update_mode: None,
            broken_since: None,
            last_error: None,
            update_id: Some(4),
        }),
    };
    let c: api::CharacterView = round_trip(&v);
    assert_eq!(c.follow_policy, Some(api::FollowPolicy::Latest));
    assert_eq!(c.versions.len(), 1);
}

#[test]
fn inbox_items() {
    let v = rt_store::inbox::Item {
        id: 1,
        url: "https://chub.ai/characters/ann/cat".into(),
        kind: "chub".into(),
        remote_id: "ann/cat".into(),
        status: "imported".into(),
        character_id: Some(2),
        message: None,
        created_at: 1,
        updated_at: 2,
    };
    let c: api::InboxItem = round_trip(&v);
    assert_eq!(c.character_id, Some(2));
}

#[test]
fn summary_parses() {
    use rt_store::memory::{Source, Summary, SummaryVersion};
    let s = Summary {
        tells_of: Vec::new(),
        id: 1,
        chat_id: 2,
        content: "They met.".into(),
        last_message_id: 9,
        content_hash: "ab".into(),
        source: Source::Generated,
        connection_id: Some(3),
        prompt: Some("Summarize.".into()),
        stale: true,
        cleared: false,
        rev: 4,
        created_at: 10,
        updated_at: 11,
    };
    let c: api::StoredSummary = round_trip(&s);
    assert_eq!(c.source, api::SummarySource::Generated);
    assert!(c.stale);
    let v = SummaryVersion {
        tells_of: Vec::new(),
        rev: 4,
        content: "They met.".into(),
        last_message_id: 9,
        content_hash: "ab".into(),
        source: Source::Manual,
        connection_id: None,
        prompt: None,
        cleared: true,
        created_at: 10,
    };
    let c: api::SummaryVersion = round_trip(&v);
    assert!(c.cleared);
    let p: api::SummaryPosition = round_trip(&rt_prompt::summary::Position::Depth);
    assert_eq!(p, api::SummaryPosition::Depth);
}

#[test]
fn memory_books_parse() {
    use rt_store::memory::books::{FullBook, MemoryBook};
    use rt_store::memory::entries::{
        End, MadeFrom, Memory, MemoryKind, MemoryVersion, MessageRef, Mode, Place, Voice,
    };
    use rt_store::memory::{Range, Source};
    let range = Range { first: 3, last: 9 };
    let made = MadeFrom {
        id: 4,
        rev: 2,
        turned_off: true,
    };
    let full = FullBook {
        book: MemoryBook {
            id: 1,
            name: "Scenes".into(),
            priority: 2,
            scope: rt_core::settings::Scope::Chat(5),
            memories: 1,
            rev: 3,
            created_at: 10,
            updated_at: 11,
        },
        memories: vec![Memory {
            id: 7,
            book_id: 1,
            kind: MemoryKind::Topic,
            title: "Gate".into(),
            content: "They met.".into(),
            keywords: vec!["gate".into()],
            mode: Mode::Keyword,
            enabled: true,
            order: 100,
            tier: 2,
            place: Place::Depth,
            depth: 4,
            role: Voice::Assistant,
            chat_id: Some(5),
            ranges: vec![range],
            made_from: vec![made],
            tells_of: Vec::new(),
            character_id: Some(8),
            learned_from: Some(MessageRef {
                chat_id: 5,
                message_id: 9,
            }),
            ended: vec![End {
                chat_id: 5,
                message_id: 12,
                read: vec![10, 11],
            }],
            source: Source::Generated,
            connection_id: Some(6),
            prompt: Some("Sum up.".into()),
            stale: true,
            rev: 2,
            created_at: 10,
            updated_at: 11,
        }],
    };
    let c: api::FullMemoryBook = round_trip(&full);
    assert_eq!(c.book.scope, "chat:5");
    assert_eq!(c.memories[0].place, api::MemoryPlace::Depth);
    assert_eq!(c.memories[0].character_id, Some(8));
    assert_eq!(c.memories[0].learned_from.unwrap().message_id, 9);
    let c: api::MemoryVersion = round_trip(&MemoryVersion {
        rev: 1,
        title: String::new(),
        content: "They met.".into(),
        keywords: vec![],
        chat_id: None,
        ranges: vec![],
        made_from: vec![],
        tells_of: Vec::new(),
        source: Source::Manual,
        connection_id: None,
        prompt: None,
        created_at: 10,
    });
    assert_eq!(c.source, api::SummarySource::Manual);
    for kind in [
        MemoryKind::Memory,
        MemoryKind::Topic,
        MemoryKind::Fact,
        MemoryKind::Relationship,
    ] {
        let _: api::MemoryKind = round_trip(&kind);
    }
    for mode in [Mode::Always, Mode::Keyword] {
        let _: api::MemoryMode = round_trip(&mode);
    }
    for place in [Place::BeforeCard, Place::AfterCard, Place::Depth] {
        let _: api::MemoryPlace = round_trip(&place);
    }
    for role in [Voice::System, Voice::User, Voice::Assistant] {
        let _: api::MemoryRole = round_trip(&role);
    }
}

#[test]
fn extension_storage_parses() {
    use rt_ext::storage::{DocChange, DocView, FullDoc, Hit, Page, Query, Revs, Usage};
    let doc = DocView {
        key: "n1".into(),
        text: Some("hi".into()),
        meta: Some(serde_json::json!({"a": 1})),
        dims: Some(2),
        rev: 3,
        updated_at: 4,
    };
    let page: api::ExtDocPage = round_trip(&Page {
        docs: vec![doc.clone()],
        next: Some("n1".into()),
    });
    assert_eq!(page.docs[0].vector, None);
    let full: api::ExtDoc = round_trip(&FullDoc {
        doc,
        vector: Some(vec![0.5, 1.0]),
    });
    assert_eq!(full.vector, Some(vec![0.5, 1.0]));
    let _: api::ExtHit = round_trip(&Hit {
        key: "n1".into(),
        rev: 3,
        meta: None,
        snippet: "hi".into(),
        score: Some(0.5),
    });
    let _: api::ExtUsage = round_trip(&Usage {
        id: None,
        rev: 0,
        bytes: 0,
        limit_bytes: 1,
        values: 0,
        docs: 0,
    });
    let _: api::SetResult = round_trip(&Revs { revs: vec![1] });

    // And the server reads what a client sends.
    let sent: DocChange = round_trip(&api::ExtDocChange {
        collection: "notes".into(),
        key: "n1".into(),
        base_rev: 0,
        doc: Some(api::ExtDocContent {
            vector: Some(vec![0.5]),
            ..Default::default()
        }),
    });
    assert_eq!(sent.doc.unwrap().vector, Some(vec![0.5]));
    let _: Query = round_trip(&api::ExtSearch {
        text: Some("hi".into()),
        ..Default::default()
    });
}

#[test]
fn extensions_parse() {
    let server = rt_store::extensions::ExtensionView {
        id: "word-count".into(),
        name: "Word count".into(),
        version: "1.0.0".into(),
        description: String::new(),
        author: "Ada".into(),
        full_access: false,
        trusted: false,
        needs: vec!["storage".into()],
        hash: "ab".into(),
        rev: 3,
        installed_at: 1,
        updated_at: 2,
        enabled: true,
        missing: vec!["storage".into()],
        user_rev: 4,
        allowed: false,
        ui: false,
        server: true,
        server_hash: Some("cd".into()),
        every_minutes: Some(60),
        paused: true,
        problem: Some(rt_store::server_extensions::Problem {
            kind: rt_store::server_extensions::ProblemKind::BadAnswer,
            event: "route".into(),
            detail: "x".into(),
            at: 5,
        }),
        st_key: Some("dice".into()),
        source: Some(rt_store::extension_sources::SourceView {
            url: None,
            checked_at: 5,
            gone: false,
            error: None,
            update: Some(rt_store::extension_sources::UpdateView {
                version: "1.1.0".into(),
                adds: vec!["chat:read".into()],
            }),
        }),
    };
    let client: api::Extension = round_trip(&server);
    assert_eq!(client.missing, ["storage"]);
    let update = client.source.unwrap().update.unwrap();
    assert_eq!(update.adds, ["chat:read"]);
    assert_eq!((client.rev, client.user_rev), (3, 4));
    let problem = client.problem.unwrap();
    assert_eq!(problem.kind, api::ExtensionProblemKind::BadAnswer);
}

#[test]
fn trackers_parse() {
    use rt_store::trackers::{ChatTracker, State, Tracker};
    let fields = rt_core::tracker::templates()[2].fields.clone();
    let server = ChatTracker {
        tracker: Tracker {
            id: 1,
            name: "Stats".into(),
            fields,
            rev: 2,
            created_at: 3,
            updated_at: 4,
        },
        on: true,
        rev: 1,
        state: Some(State {
            id: 5,
            message_id: 6,
            swipe_index: 0,
            values: [("1".to_string(), serde_json::json!({ "Mira": { "2": 80 } }))]
                .into_iter()
                .collect(),
            edited: false,
            rev: 1,
            updated_at: 7,
        }),
    };
    let client: api::ChatTracker = round_trip(&server);
    let field = &client.tracker.fields[0];
    assert_eq!(field.kind, api::TrackerFieldKind::Characters);
    assert_eq!(field.fields[0].max, Some(100.0));
    assert_eq!(client.state.unwrap().values["1"]["Mira"]["2"], 80);
}
