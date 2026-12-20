// SPDX-License-Identifier: AGPL-3.0-or-later
// Tags and sources: the Tags page, tag review and merge suggestions, the tag
// picker on a character, linking cards to their source, source updates, the
// import inbox and the image archive.

export const tags = {
  sites: {
    chub: "Chub",
    botbooru: "Botbooru",
    risu: "RisuRealm",
    url: "Link",
    drop: "Folder",
  },
  retry: "Retry",
  findCard: "Find a card",
  linking: "Linking…",
  looking: "Looking…",
  by: "by {name}",
  picker: {
    folder: "folder",
    pending: "New from an import, waiting for review on the Tags page",
    remove: "Remove tag {name}",
    add: "Add a tag",
  },
  page: {
    find: "Find a tag",
    newName: "New tag name",
    add: "Add tag",
    loading: "Loading tags…",
    empty: "No tags yet. Add one here or from a character's editor.",
    summary: {
      one: "{count} tag. Folder tags are listed first on the Characters page. Colors show on the chips.",
      other:
        "{count} tags. Folder tags are listed first on the Characters page. Colors show on the chips.",
    },
    selectedTags: "Selected tags",
    selected: "{count} selected",
    mergeInto: "Merge into",
    keepTag: "Tag to keep",
    merge: "Merge",
    clear: "Clear",
    select: "Select {name}",
    isNew: "new",
    isNewHint: "From an imported card, waiting for review above",
    nameOf: "Name of {name}",
    folder: "Folder",
    colorOf: "Color of {name}",
    noColor: "No color",
    deleteTag: "Delete {name}",
    noMatch: "No tag matches “{query}”.",
    removedTag: "a removed tag",
    mergeConfirm:
      'Merge {names} into "{into}"? Their characters get "{into}", the merged tags go to the trash, and later imports file these names under "{into}".',
    merged: {
      one: 'Merged into "{into}"; {count} character gained it.',
      other: 'Merged into "{into}"; {count} characters gained it.',
    },
    deleteOne: 'Delete the tag "{name}"?',
    deleteMany: "Delete {count} tags?",
    loseIt: {
      one: "{count} character loses it and keeps everything else.",
      other: "{count} characters lose it and keep everything else.",
    },
    loseThem: {
      one: "{count} character loses them and keeps everything else.",
      other: "{count} characters lose them and keep everything else.",
    },
    laterOne:
      "Later imports leave this name off. You can restore from the trash.",
    laterMany:
      "Later imports leave these names off. You can restore from the trash.",
    rules: "Import rules",
    rulesAbout:
      "Saved by merges and deletes. Each import from SillyTavern follows them; spelling variants of a name count as the same name. Removing a rule changes nothing already imported.",
    filedUnder: 'filed under "{name}"',
    leftOff: "left off",
    removeRule: "Remove",
  },
  review: {
    title: "New tags from imports",
    modes: "How to treat new tags",
    mode: {
      open: {
        label: "Open",
        text: "New tags from imported cards are added as they are.",
      },
      suggest: {
        label: "Review",
        text: "New tags are added and shown, and listed here so you can keep, merge or delete them.",
      },
      strict: {
        label: "Strict",
        text: "New tags stay hidden from your cards until you approve them here.",
      },
    },
    rulesApply:
      "Merge and delete rules and spelling variants apply in every mode.",
    waiting: "{count} waiting",
    waitingSelected: "{count} waiting, {selected} selected",
    keepSelected: "Keep selected",
    keepAll: "Keep all",
    mergeInto: "Merge into",
    mergeIntoPick: "Merge into…",
    isNew: "{name} (new)",
    merge: "Merge",
    select: "Select {name}",
    hidden: "hidden",
    hiddenHint: "Hidden from your cards until you keep it",
    cards: { one: "{count} card", other: "{count} cards" },
    keep: "Keep",
    none: "No new tags waiting.",
    kept: { one: "Tag kept.", other: "{count} tags kept." },
    mergeConfirm: {
      one: 'Merge "{name}" into "{into}"? Later imports file this name under "{into}".',
      other:
        'Merge {count} tags into "{into}"? Later imports file these names under "{into}".',
    },
    merged: 'Merged into "{name}".',
    deleteConfirm: {
      one: 'Delete "{name}"? Later imports leave this name off. You can restore from the trash.',
      other:
        "Delete {count} tags? Later imports leave these names off. You can restore from the trash.",
    },
    deleted: "Deleted.",
  },
  suggest: {
    title: "Similar tags",
    threshold: "Match at least",
    thresholdLabel: "Similarity threshold",
    find: "Find similar tags",
    again: "Look again",
    about:
      'Finds plurals and tags that mean the same thing. Lower numbers find more, with more wrong guesses. Merging works like the Merge button above and saves an import rule; "Different" stops that pair from being suggested again.',
    firstRun:
      "Looking… The first time downloads the matching model (about 130 MB), which can take a few minutes.",
    none: "No suggestions at {threshold}. Try a lower number.",
    count: { one: "{count} suggestion.", other: "{count} suggestions." },
    keep: "Keep {name}",
    plural: "plural",
    alike: "{percent}% alike",
    merge: "Merge",
    mergeHint: "Move its characters to {name}",
    different: "Different",
    differentHint: "Not the same; do not suggest again",
  },
  link: {
    which: "Which cards",
    withIds: "With a source id ({count})",
    withoutIds: "Without one ({count})",
    about:
      "These cards carry the id of the site they came from. Linking lets RustyTavern check them for updates and spot cards you already have. Nothing is downloaded now. Cards linked to Botbooru are never checked automatically; use Check for updates on one when you want to know.",
    looking: "Looking through your cards…",
    nothing: "Nothing to link: every card with a source id is linked already.",
    nothingWithout: {
      one: "Nothing to link: every card with a source id is linked already, and {count} card carries none.",
      other:
        "Nothing to link: every card with a source id is linked already, and {count} cards carry none.",
    },
    selectAll: "Select all",
    selectShown: "Select shown",
    selectNone: "Select none",
    selectNoneShown: "Select none shown",
    selectedOf: "{selected} of {total} selected",
    noId: {
      one: "· {count} card has no source id",
      other: "· {count} cards have no source id",
    },
    linkCount: { one: "Link {count} card", other: "Link {count} cards" },
    linkOne: "Link {name}",
    sourceFor: "Source for {name}",
    linked: { one: "Linked {count} card.", other: "Linked {count} cards." },
    linkedSkipped: {
      one: "Linked {count} card; {skipped} already had a source.",
      other: "Linked {count} cards; {skipped} already had a source.",
    },
  },
  sources: {
    about:
      "These cards carry no source id. RustyTavern can search Chub for each by name, read the closest results and compare their text with yours. Nothing is downloaded into your library and nothing is linked until you pick a match. Only Chub is searched: Botbooru does not allow automated searches and RisuRealm has no public search.",
    allLinked:
      "Every card without a source id has been linked or there are none.",
    stop: "Stop after this card",
    searchAll: "Search Chub for each card",
    searchLeft: "Search the {count} left",
    summary: {
      one: "{count} card without a source id. Searches run one card at a time and take a few seconds each.",
      other:
        "{count} cards without a source id. Searches run one card at a time and take a few seconds each.",
    },
    summaryFound: {
      one: "{count} card without a source id, {found} with possible matches. Searches run one card at a time and take a few seconds each.",
      other:
        "{count} cards without a source id, {found} with possible matches. Searches run one card at a time and take a few seconds each.",
    },
    character: "Character {id}",
    find: "Find on Chub",
    searching: "Searching Chub…",
    noMatch: {
      one: "No match on Chub ({count} result looked at, {compared} read and compared). It may not be on Chub, or its title there may differ.",
      other:
        "No match on Chub ({count} results looked at, {compared} read and compared). It may not be on Chub, or its title there may differ.",
    },
    scoreHint: "How closely the name, creator and notes match",
    sameText: "Same text",
    sameTextHint: "The card text at Chub matches yours",
    likely: "Likely",
    link: "Link",
    linked: "Linked to {name} on Chub.",
    alreadyLinked: "This card already has a source.",
  },
  updates: {
    title: "Updates",
    atSource: "At the source",
    newCard: "New card",
    unchanged: "No changes at the source.",
    gone: "The card is no longer at its source. Your copy is kept.",
    newer: "The source has a newer card. See below.",
    taken: "Update taken. The previous version is in the history.",
    empty: "(empty)",
    field: {
      firstMes: "First message",
      mesExample: "Example messages",
      alternateGreetings: "Other greetings",
      characterBook: "Lorebook",
      systemPrompt: "System prompt",
      postHistoryInstructions: "Post-history instructions",
      creatorNotes: "Creator notes",
    },
    checking: "Checking…",
    check: "Check for updates",
    dropped: "A changed copy of this card was dropped in your drop folder.",
    auto: "Check automatically",
    every: "every",
    daysLabel: "Days between checks",
    days: "days",
    daysDefault: "days (your default)",
    botbooru:
      "Botbooru cards are not checked automatically. Use Check for updates when you want to know.",
    found: "Found {when}.",
    foundChanged: "Found {when}, changed at the source {changed}.",
    yours: "You changed {fields} since the last sync.",
    hiddenOnly: "Only details that are not shown here changed.",
    youToo: "you changed this too",
    keepMine: "Keep mine",
    now: "Now",
    image: "Image",
    current: "Current",
    take: "Take the update",
  },
  inbox: {
    status: {
      queued: "Waiting",
      importing: "Importing…",
      imported: "Imported",
      existing: "Already in your library",
      failed: "Failed",
    },
    dropTitle: "Drop folder",
    dropAbout:
      "Copy card files (PNG, JSON, CHARX or WebP) into this folder on the computer running RustyTavern and they are imported within a few seconds. A card you already have is matched instead of added twice; if it changed, the changes wait as an update on that character.",
    copy: "Copy",
    noFolder:
      "Your account name is not a plain folder name, so it has no drop folder.",
    after: "After a file is imported,",
    afterMove: "move it to the imported folder inside",
    afterDelete: "delete it",
    notCards:
      "Files that are not cards are left alone; a file too large to be a card goes to the failed folder.",
    sendTitle: "Send cards from a card site",
    sendAbout:
      'A userscript adds a "Send to RustyTavern" button on Botbooru, Chub and RisuRealm card pages. The card is imported here on the server, even with no RustyTavern tab open, and cards you already have are marked on those sites.',
    experimental: "Experimental:",
    experimentalText:
      "the userscript has not been tried on the live sites yet.",
    step1:
      "Install a userscript manager such as Tampermonkey or Violentmonkey.",
    step2: "Install the RustyTavern userscript",
    step3:
      "Make a token below, then in the script's menu set this server's address ({origin}) and paste the token.",
    makeNew: "Make a new token",
    make: "Make a token",
    tokenMade: "Current token made {when}.",
    noToken: "No token yet.",
    copyNow: "Copy this token now.",
    copyNowText:
      "It is shown only once. Anyone with it can add cards to your inbox, so keep it to your userscript.",
    tokenLabel: "Inbox token",
    done: "Done",
    newConfirm:
      "Make a new token? The old one stops working, so the userscript needs the new one.",
    tokenCopied: "Token copied.",
    folderCopied: "Folder path copied.",
    copyFailed: "Could not copy. Select the token and copy it by hand.",
    arrived: "Arrived",
    nothing:
      "Nothing yet. Cards sent with the userscript or dropped in the folder show up here.",
    review: "Review the update",
    changed: "Matched; it changed",
    kept: "Finished items are kept for 30 days.",
  },
  archive: {
    title: "Image archive",
    about:
      "Old card images that no current card, persona or waiting update uses can move into the archive as compressed copies. They keep their links and still open; thumbnails stay as they are. Shared by everyone on this server.",
    replaced: "Replaced at least {days} days ago",
    replacedLabel: "Days since replaced",
    minSize: "and at least {size} KB",
    minSizeLabel: "Smallest size in KB",
    character: "Character",
    all: "All characters",
    thisCharacter: "this character",
    images: { one: "{count} image", other: "{count} images" },
    kb: "{n} KB",
    mb: "{n} MB",
    gb: "{n} GB",
    canArchive: "{images} ({size}) can be archived.",
    canArchiveOf: "{images} of {name} ({size}) can be archived.",
    nothing: "Nothing to archive with these limits.",
    nothingOf: "Nothing of {name} to archive with these limits.",
    inArchive: "In the archive: {images}, {size} stored in {stored}.",
    confirm: "Confirm",
    confirmRun: {
      one: "Move {images} into the archive? You can put it back at any time.",
      other:
        "Move {images} into the archive? You can put them back at any time.",
    },
    confirmRunOf: {
      one: "Move {images} of {name} into the archive? You can put it back at any time.",
      other:
        "Move {images} of {name} into the archive? You can put them back at any time.",
    },
    confirmRestore: "Put back every archived image?",
    confirmRestoreOf: "Put back every archived image of {name}?",
    working: "Working…",
    run: "Archive",
    putBack: "Put back",
    runCount: "Archive {images}…",
    putBackAll: "Put back archived images…",
    putBackAllOf: "Put back archived images of {name}…",
    archived: "Archived {images}: {size} now takes {stored}.",
    damaged:
      "Put back {images}. {damaged} could not be read and stayed in the archive.",
    restored: "Put back {images}.",
    nothingArchived: "Nothing was archived.",
  },
} as const;
