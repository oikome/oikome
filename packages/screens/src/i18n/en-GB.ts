// Copyright 2025 The Oikome Authors
// SPDX-License-Identifier: Apache-2.0
//
// British English: American English with British spelling and words. Dates
// and numbers already come out the British way (`format.ts`).

import { en } from "./en";
import type { Strings } from "./en";
import { overlay } from "./helpers";

export const enGB: Strings = overlay(en, {
  tags: {
    favorite: "Favourite",
    unfavorite: "Remove Favourite",
    favoritesOnly: "Favourites only",
  },
  filters: {
    title: "Saved filters",
    badge: "Filter",
    from: "From",
    folder: (folder: string) => `Folder: ${folder}`,
    tag: (tag: string) => `Tag: ${tag}`,
    favorites: "Favourites",
    saveAs: "Save as Collection…",
    saveTitle: "Save as Collection",
    edit: "Edit conditions",
    nameLabel: "Collection name",
    nameRule: "Use 1 to 64 characters, without control characters.",
    modeLabel: "How the collection should follow this filter",
    keepUpdated: "Keep Updated",
    keepUpdatedBody: "The collection follows this filter as files change.",
    onlyTheseFiles: "Only These Files",
    onlyTheseFilesBody: "The collection keeps the files that match right now.",
    fixedFilesBody:
      "This collection keeps its existing files, unchanged. Changing the conditions here does not add or remove them.",
    nothingCopied: (files: number) =>
      `${files} ${files === 1 ? "file" : "files"}. Nothing is copied.`,
    delete: "Delete filter",
    deleteTitle: (name: string) => `Delete filter “${name}”?`,
    deleteBody: "The files stay where they are.",
    noFiles: "No files match this filter.",
  },
  explorer: {
    color: "Colour",
    colorNote: "a colour for each value",
    summarizeBy: "Summarise By",
    sqlBody: "The DuckDB query your data centre ran for this chart. Each ?n is bound to the value listed below it, never written into the query. Copy SQL writes the values in, so it runs as it is.",
  },
  brandSubtitle: "My data centre",
  defaultName: "My data centre",
  toast: {
    renamed: (name: string) => `Your data centre is now called ${name}.`,
  },
  reasons: {
    invite_other: "This invite is for another data centre; ask them to share with your ID, from Settings.",
    backup_other_key: "The backups in that folder were made by another data centre. Choose another folder.",
    backup_key_needed: "This data centre's identity does not open these backups. Enter its recovery key to open them.",
    plugin_catalog_off: "This data centre doesn't read the plugin catalogue.",
    plugin_registry_unavailable: "The plugin catalogue couldn't be reached. Check the internet connection and try again.",
    plugin_catalog_invalid: "The plugin catalogue sent something Oikome can't use. Try again later.",
    plugin_registry_checksum: "The downloaded plugin doesn't match the catalogue, so it wasn't added. Try again later.",
    plugin_catalog_version_unknown: "That version is no longer in the plugin catalogue. Check for updates and try again.",
  },
  plugins: {
    stateRemoved: "Removed from the Catalogue",
    folderUpdates: "Added from a folder, so it isn't updated from the catalogue.",
    catalogNotRead: "The plugin catalogue hasn't been read yet. Check Now reads it.",
  },
  mobile: {
    welcomeBody: "Your data centre at home, on this iPhone.",
    nodeVersion: "Data centre version",
    removeBody: "This phone immediately loses access to the data centre. Its next request is refused.",
    forgetBody:
      "The data centre can't be reached, so only this iPhone forgets it. To revoke its access, remove it under Sharing › My devices on the computer.",
    reachWhy: "Let this iPhone reach your data centre from outside your network?",
    errors: {
      unreachable: "Can't reach the data centre: the computer may be off or asleep. Keep both devices on the same Wi-Fi while pairing.",
      mobile_protocol_incompatible: "The iPhone app and the data centre are incompatible versions. Both are listed in Settings.",
      keychain_failed: "Oikome cannot use this iPhone's Keychain. Restart the app; if this continues, reinstall it before pairing again.",
    } as Record<string, string>,
  },
  backup: {
    bannerBody:
      "It is your identity. If you lose this computer, no one else can recover your data centre.",
  },
  recovery: {
    lede:
      "This key is your identity. If this computer is lost, the key is the only way to get your data centre back. No one else has a copy.",
    fileIntro: "Oikome recovery key. Keep it secret: whoever has it can act as your data centre.",
  },
  onboarding: {
    welcomeLede: "Your own data centre, on your own computer. Two choices, both already made for you.",
    namedAfter: (first: string) => `${first}'s data centre`,
    restoreHelp:
      "To restore a data centre you had before, stop Oikome, run `oikome identity restore` with a new, empty data folder, and start Oikome again.",
    doneLede:
      "Your data centre is ready, with examples to look around: a travel creator’s year in Xinjiang, kept as notes, TikTok numbers and photos. Remove them whenever you like.",
  },
  home: {
    center: "This data centre",
    keySaved: "Your recovery key is stored. With it, this data centre can come back on a new computer.",
    start: {
      question: (collection: string) => `Summarise what’s in my ${collection} collection in Oikome.`,
      questionAny: "Summarise what’s in my Oikome collections.",
    },
  },
  collections: {
    fromElsewhere: "From another data centre",
    youGetLive: "View live: read from their data centre",
  },
  sharing: {
    inviteBody: (name: string, space: string) =>
      `Send it to ${name} any way you like. When they add it in Oikome, ${space} shows up under Shared With You. Only ${name}'s data centre can use it, and it is shown only now.`,
    acceptFailed: (from: string) => `Couldn't add it. Check that ${from}'s data centre is on, then try again.`,
  },
  activity: {
    detailOrganizedFavorites: "Favourites changed.",
    setUp: (who: string) => `${who} set up this data centre`,
    detailSetUp:
      "You set up this data centre on this computer. What it keeps is in your data folder, as plain files and its own records.",
    detailKey:
      "You said the recovery key is stored somewhere safe. With it, this data centre can be brought back on a new computer.",
    detailCopy: (who: string, what: string) => `${who}'s data centre fetched the newest copy of ${what}.`,
    detailSawSkills: (who: string) =>
      `${who}'s data centre asked which of your skills you show them, and was given only those.`,
  },
  assistants: {
    organize: "Allow Organising",
    organizeHint:
      "An allowed agent may add and remove tags, mark favourites and save filters or files as collections; it never changes, moves or deletes a file.",
  },
  settings: {
    recoveryBody:
      "It is your identity. With it, this data centre can be brought back on a new computer.",
    centerTitle: "Data Centre Details",
    xmpTitle: "RAW XMP sidecars",
    xmpWrite: "Write tags to XMP sidecars beside RAW files",
  },
  dataBackup: {
    what: "Backups hold this data centre's data folder, encrypted with a key from its recovery key. Original files that collections view where they are, passwords and sign-ins are not included.",
    restoreBody: "Turn this data centre back to one of its backups. Choose where the backups are, then which one.",
    replaces: (date: string) =>
      `The backup from ${date} replaces what this data centre holds now: its collections, tables and settings. Changes made since then are lost.`,
    replacesNewest: (folder: string) =>
      `The newest backup of this data folder in ${folder} replaces what this data centre holds now: its collections, tables and settings. Changes made since then are lost.`,
    keyHint: "The key saved when this data centre was set up.",
  },
  ios: {
    localNetworkUse: "Oikome connects to your data centre on your local network so you can view Home, collections and files.",
  },
});
