// Copyright 2025 The Oikome Authors
// SPDX-License-Identifier: Apache-2.0
//
// What Oikome's screens ask a node for (architecture v3 §13.4). Screens
// depend on `NodeClient` only. `HttpClient` implements it for the web app
// served by the owner's node (`oikome serve --web`); the browser node (on a
// phone) and the desktop app will bring their own implementations.

import type {
  AcceptInvite,
  AcceptedInvite,
  AccessItem,
  AddInPlaceFiles,
  AddInPlaceFolder,
  AnalyzeDataset,
  AnalysisChart,
  AnalysisValues,
  ChartResult,
  AnalysisSummary,
  AnalysisTableRef,
  AnalysisViewRef,
  RemoveAnalysisView,
  SaveAnalysisView,
  BuildAnalysis,
  ExtensionRef,
  FileAnalysis,
  SetAnalysisField,
  SetAnalysisType,
  AnalysisProfile,
  DatasetAnalysis,
  DatasetProfile,
  KnowledgeChunk,
  KnowledgeChunksRequest,
  KnowledgeStatus,
  ExtensionDownload,
  RetrievalResults,
  RetrievalTest,
  SetKnowledgeChunk,
  SetKnowledgeModel,
  EmbeddingModel,
  ModelRef,
  SkillInfo,
  ContactSkillRef,
  ContactSkills,
  ContactSkillsQuery,
  GetContactSkill,
  NewSkill,
  OwnSkill,
  OwnSkillDetail,
  SaveSkillMd,
  SetSkillDownload,
  SetSkillEnabled,
  ShareSkill,
  ShowSkills,
  SkillName,
  SkillPreview,
  SkillSourcePath,
  SkillSourcePreview,
  SkillTicket,
  ApiError,
  Assistant,
  AssistantCollections,
  AssistantConnected,
  AssistantOrganizing,
  AssistantRef,
  ConnectAssistant,
  InstallAssistant,
  OrganizingUndone,
  UndoAssistantOrganizing,
  Borrowed,
  BorrowedJobs,
  FileItem,
  FileListing,
  FileRef,
  EditTags,
  ListFiles,
  RenameTag,
  SetFavorite,
  TagName,
  TagPage,
  TagSummary,
  ViewInPlace,
  XmpSidecars,
  FilterPage,
  FilterRef,
  SaveFilter,
  UpdateFilter,
  SavedFilter,
  BorrowedJobsOf,
  BorrowedRef,
  Contact,
  ContactInput,
  CountReadsByOthers,
  ReadsByOthers,
  DidRef,
  Empty,
  ErrorCode,
  InstallPlugin,
  Invite,
  InviteCode,
  InvitePage,
  InviteRef,
  Lending,
  LendingSaved,
  Network,
  ListAccess,
  ListInvites,
  ListShares,
  NewShare,
  NewSpace,
  NewPublicShare,
  PublicAuthRequest,
  PublicAuthVerification,
  PublicChallenge,
  PublicManifest,
  PublicQuery,
  PublicSession,
  PublicShare,
  PublicShareRef,
  NodeInfo,
  NodeName,
  StatusIgnore,
  StatusIgnoreRef,
  Plugin,
  PluginCollections,
  PluginFolder,
  PluginRead,
  PluginRef,
  SetPluginNetwork,
  BrowsePlugins,
  CatalogPluginRef,
  PluginBrowse,
  PluginCheck,
  PluginSwitch,
  ReadFileRows,
  ReadRow,
  ReadRows,
  RecoveryKey,
  RemovedContact,
  RevokedShare,
  RunSql,
  Search,
  SearchResults,
  Share,
  ShareRef,
  ShareSpace,
  DeleteGroup,
  Group,
  GroupChanged,
  GroupMembers,
  GroupRename,
  GroupShare,
  GroupShareRef,
  NewGroup,
  RemoveGroupMember,
  ShareWithGroup,
  StoppedGroupShare,
  ShowFolder,
  SaveTextFile,
  SaveTo,
  Saved,
  SavedConfirmation,
  RevokeSaveConfirmation,
  SetLending,
  SetNetwork,
  UseBorrowed,
  DailyTotals,
  DailyTotalsOf,
  SpaceRef,
  SpaceSummary,
  SqlDone,
  StorageSummary,
  NewStorage,
  DefaultStorage,
  Device,
  DevicePairing,
  DevicePairingRef,
  NewDevicePairing,
  StorageRef,
  StartDropbox,
  FinishDropbox,
  DropboxApp,
  DropboxSignIn,
  StartGoogleDrive,
  GoogleApp,
  GoogleSignIn,
  HomeCards,
  PinRef,
  DropSpace,
  ImportFiles,
  SourceSummary,
  NewSource,
  NewNotionSource,
  UpdateNotionSource,
  NotionSearch,
  NotionSearchItem,
  PauseSource,
  SetSourceEvery,
  SourceRef,
  ConvertSource,
  ConvertedSource,
  BackupSettings,
  BackupPlaceRef,
  BackupInfo,
  BackupItem,
  RestoreBackup,
  RestoredBackup,
  SourceRun,
  FoundPlace,
  FolderRef,
  FolderListing,
  TableSummary,
} from "@oikome/api";
import { tableFromIPC } from "apache-arrow";
import type { Table } from "apache-arrow";

export type * from "@oikome/api";

/** Rows of a table page or a SQL result. */
export interface RowsResult {
  table: Table;
  /** Whether the node cut the result off at its size limit. */
  truncated: boolean;
}

/** What `runSql` returns: rows, or what the last statement changed. */
export type SqlResult = ({ kind: "rows" } & RowsResult) | ({ kind: "done" } & SqlDone);

/** Everything a screen can ask a node for. */
export interface NodeClient {
  nodeInfo(): Promise<NodeInfo>;
  createDevicePairing(request: NewDevicePairing): Promise<DevicePairing>;
  devicePairing(request: DevicePairingRef): Promise<DevicePairing>;
  listDevices(): Promise<Device[]>;
  removeDevice(request: DidRef): Promise<Empty>;
  renameNode(request: NodeName): Promise<NodeInfo>;
  listStatusIgnores(): Promise<StatusIgnore[]>;
  ignoreStatus(request: StatusIgnore): Promise<StatusIgnore[]>;
  unignoreStatus(request: StatusIgnoreRef): Promise<StatusIgnore[]>;
  recoveryKey(): Promise<RecoveryKey>;
  confirmRecoveryKey(): Promise<NodeInfo>;
  listSpaces(): Promise<SpaceSummary[]>;
  createSpace(request: NewSpace): Promise<SpaceSummary>;
  /** Remove a collection, or leave one shared with you; `unpin` also takes it off Home. */
  dropSpace(request: DropSpace): Promise<Empty>;
  listTables(request: SpaceRef): Promise<TableSummary[]>;
  datasetProfile(request: SpaceRef): Promise<DatasetProfile>;
  analyzeDataset(request: AnalyzeDataset): Promise<DatasetAnalysis>;
  /** What a folder collection's data files can make for analysis, and the tables made. */
  fileAnalysis(request: SpaceRef): Promise<FileAnalysis>;
  /** Make the analysis tables the owner chose of a folder collection's files. */
  buildAnalysis(request: BuildAnalysis): Promise<FileAnalysis>;
  /** Remove an analysis table made of files: it is dropped, its files are not touched. */
  removeAnalysisTable(request: AnalysisTableRef): Promise<FileAnalysis>;
  installExtension(request: ExtensionRef): Promise<ExtensionDownload>;
  /** Correct what a column of an analysis table is for. */
  setAnalysisField(request: SetAnalysisField): Promise<FileAnalysis>;
  /** Read a column of an analysis table as another type, or as DuckDB read it again. */
  setAnalysisType(request: SetAnalysisType): Promise<FileAnalysis>;
  /** An analysis table's totals by month and by category. */
  analysisSummary(request: AnalysisTableRef): Promise<AnalysisSummary>;
  /** What a chart of an analysis table shows, computed by the node from the chart's description. */
  analysisChart(request: AnalysisChart): Promise<ChartResult>;
  /** The values a column of an analysis table holds, for a filter to choose from. */
  analysisValues(request: AnalysisValues): Promise<string[]>;
  /** Keep a view with its analysis table: a new one, or by its id one saved before. */
  saveAnalysisView(request: SaveAnalysisView): Promise<FileAnalysis>;
  /** Publish a saved chart to Home as its latest snapshot. */
  publishHomeChart(request: AnalysisViewRef): Promise<NodeInfo>;
  /** Remove a saved view; its table stays. */
  removeAnalysisView(request: RemoveAnalysisView): Promise<FileAnalysis>;
  analysisProfile(request: SpaceRef): Promise<AnalysisProfile>;
  /** What an AI can read of a collection: prepared or not, each original. */
  knowledgeStatus(request: SpaceRef): Promise<KnowledgeStatus>;
  /** Prepare a collection's documents for AI; it continues in the background. */
  prepareKnowledge(request: SpaceRef): Promise<KnowledgeStatus>;
  retryKnowledge(request: SpaceRef): Promise<KnowledgeStatus>;
  /** The first chunks Prepare would make, without writing anything. */
  knowledgePreview(request: SpaceRef): Promise<KnowledgeChunk[]>;
  knowledgeChunks(request: KnowledgeChunksRequest): Promise<KnowledgeChunk[]>;
  setKnowledgeChunk(request: SetKnowledgeChunk): Promise<Empty>;
  retrievalTest(request: RetrievalTest): Promise<RetrievalResults>;
  /** Start downloading and installing the DuckDB extension knowledge needs; `knowledgeStatus` says how far it is. */
  installLance(): Promise<ExtensionDownload>;
  /** Search a collection by meaning with a model as well as by words, or by words only. */
  setKnowledgeModel(request: SetKnowledgeModel): Promise<KnowledgeStatus>;
  /** The embedding models, where each is, and the collections using it. */
  listModels(): Promise<EmbeddingModel[]>;
  /** Start downloading a model; it runs on this computer. */
  downloadModel(request: ModelRef): Promise<EmbeddingModel>;
  removeModel(request: ModelRef): Promise<Empty>;
  /** The skills (folders with SKILL.md) of a collection prepared for AI. */
  knowledgeSkills(request: SpaceRef): Promise<SkillInfo[]>;
  /** Once, on a new data center: the examples. */
  addExamples(): Promise<SpaceSummary[]>;
  listStorages(): Promise<StorageSummary[]>;
  addStorage(request: NewStorage): Promise<StorageSummary>;
  setDefaultStorage(request: DefaultStorage): Promise<StorageSummary[]>;
  removeStorage(request: StorageRef): Promise<StorageSummary[]>;
  /** The owner's Dropbox app this node remembers, by its App key. */
  dropboxApp(): Promise<DropboxApp>;
  /** Dropbox's sign-in page and pending ID; the page opens in another tab. */
  startDropbox(request: StartDropbox): Promise<DropboxSignIn>;
  /** Finish connecting with the authorization code Dropbox showed. */
  finishDropbox(request: FinishDropbox): Promise<StorageSummary>;
  /** The owner's Google app this node remembers, by its client ID. */
  googleApp(): Promise<GoogleApp>;
  /** Google's sign-in page for connecting the owner's Google Drive; the app goes there. */
  startGoogleDrive(request: StartGoogleDrive): Promise<GoogleSignIn>;
  setHomeCards(request: HomeCards): Promise<NodeInfo>;
  /** Pin a collection, or a folder or file in it, to Home as a card of its own. */
  pinToHome(request: PinRef): Promise<NodeInfo>;
  /** Take a pinned collection, folder or file off Home. */
  unpinFromHome(request: PinRef): Promise<NodeInfo>;
  listSources(): Promise<SourceSummary[]>;
  addSource(request: NewSource): Promise<SourceSummary>;
  searchNotion(request: NotionSearch): Promise<NotionSearchItem[]>;
  searchNotionSource(request: SourceRef): Promise<NotionSearchItem[]>;
  addNotionSource(request: NewNotionSource): Promise<SourceSummary>;
  updateNotionSource(request: UpdateNotionSource): Promise<SourceSummary>;
  pullSource(request: SourceRef): Promise<SourceSummary>;
  pauseSource(request: PauseSource): Promise<SourceSummary>;
  setSourceEvery(request: SetSourceEvery): Promise<SourceSummary>;
  listSourceRuns(request: SourceRef): Promise<SourceRun[]>;
  removeSource(request: SourceRef): Promise<SourceSummary[]>;
  /** A CSV source's file joins a file collection; its analysis table is made and the source stops. */
  convertSourceToFile(request: ConvertSource): Promise<ConvertedSource>;
  /** Settings › Backup: where backups go, the job under way and how the last ones ended. */
  backupInfo(): Promise<BackupInfo>;
  /** Turn backups on, or change where they go and when; nothing is backed up until the time comes. */
  setBackup(request: BackupSettings): Promise<BackupInfo>;
  /** Turn backups off; the places, the time and the backups made stay. */
  turnOffBackup(): Promise<BackupInfo>;
  /** The backups kept at one place, the newest first. */
  listBackups(request: BackupPlaceRef): Promise<BackupItem[]>;
  /** Back up now, in the background; follow it with backupInfo. */
  backUpNow(): Promise<BackupInfo>;
  /** Read the whole backup place back, in the background. */
  checkBackup(): Promise<BackupInfo>;
  /** Turn this data center back to a backup of this data folder, when Oikome is started again. */
  restoreFromBackup(request: RestoreBackup): Promise<RestoredBackup>;
  showSourceFiles(request: SourceRef): Promise<Empty>;
  findPlaces(): Promise<FoundPlace[]>;
  listFolders(request?: FolderRef): Promise<FolderListing>;
  readRows(request: ReadRows): Promise<RowsResult>;
  readRow(request: ReadRow): Promise<RowsResult>;
  search(request: Search): Promise<SearchResults>;
  runSql(request: RunSql): Promise<SqlResult>;
  /** Agents › Skills: the owner's skills in Skills/, by name. */
  listOwnSkills(): Promise<OwnSkill[]>;
  ownSkillDetail(request: SkillName): Promise<OwnSkillDetail>;
  createSkill(request: NewSkill): Promise<OwnSkill>;
  inspectSkillSource(request: SkillSourcePath): Promise<SkillSourcePreview>;
  addSkillFrom(request: SkillSourcePath): Promise<OwnSkill>;
  saveSkillMd(request: SaveSkillMd): Promise<OwnSkillDetail>;
  setSkillEnabled(request: SetSkillEnabled): Promise<OwnSkill>;
  shareSkill(request: ShareSkill): Promise<OwnSkill>;
  setSkillDownload(request: SetSkillDownload): Promise<OwnSkill>;
  checkSkillDownload(request: SkillName): Promise<OwnSkill>;
  deleteSkill(request: SkillName): Promise<Empty>;
  showSkillsFolder(request: ShowSkills): Promise<Empty>;
  /** A one-time link to a ZIP of the skill; `skillZipUrl` makes it an address. */
  skillDownloadLink(request: SkillName): Promise<SkillTicket>;
  skillZipUrl(ticket: SkillTicket): string;
  /** The skills contacts show the owner; with `refresh`, every contact is asked first. */
  contactSkills(request: ContactSkillsQuery): Promise<ContactSkills>;
  previewContactSkill(request: ContactSkillRef): Promise<SkillPreview>;
  getContactSkill(request: GetContactSkill): Promise<OwnSkill>;
  listContacts(): Promise<Contact[]>;
  addContact(request: ContactInput): Promise<Contact>;
  renameContact(request: ContactInput): Promise<Contact>;
  removeContact(request: DidRef): Promise<RemovedContact>;
  shareSpace(request: ShareSpace): Promise<NewShare>;
  listShares(request?: ListShares): Promise<Share[]>;
  revokeShare(request: ShareRef): Promise<RevokedShare>;
  /** Contact groups (#38), by name. */
  listGroups(): Promise<Group[]>;
  createGroup(request: NewGroup): Promise<Group>;
  renameGroup(request: GroupRename): Promise<Group>;
  /** Add contacts to a group; `share` also gives them its active shares. */
  addGroupMembers(request: GroupMembers): Promise<Group>;
  /** Take someone out of a group; `stop` stops the shares they have through it. */
  removeGroupMember(request: RemoveGroupMember): Promise<GroupChanged>;
  /** Delete a group; `stop` stops its shares, otherwise each member's becomes their own. */
  deleteGroup(request: DeleteGroup): Promise<GroupChanged>;
  /** Share with each member of a group; the invites go out in the background. */
  shareWithGroup(request: ShareWithGroup): Promise<GroupShare>;
  listGroupShares(request?: ListShares): Promise<GroupShare[]>;
  stopGroupShare(request: GroupShareRef): Promise<StoppedGroupShare>;
  /** A page of the invites here, open ones first, and how many there are. */
  listInvites(request?: ListInvites): Promise<InvitePage>;
  addInvite(request: InviteCode): Promise<Invite>;
  acceptInvite(request: AcceptInvite): Promise<AcceptedInvite>;
  /** Decline an invite, or remove one that ended. */
  declineInvite(request: InviteRef): Promise<Empty>;
  /** Remove every invite that ended, at once. */
  clearEndedInvites(): Promise<Empty>;
  lending(): Promise<Lending>;
  setLending(request: SetLending): Promise<LendingSaved>;
  /** How this computer is reached from outside its network, what for, and what the owner chose. */
  network(): Promise<Network>;
  setNetwork(request: SetNetwork): Promise<Network>;
  listBorrowed(): Promise<Borrowed[]>;
  stopBorrowing(request: BorrowedRef): Promise<Borrowed[]>;
  /** Send big summaries of collections shared with its owner there, or stop. */
  useBorrowed(request: UseBorrowed): Promise<Borrowed[]>;
  /** What was sent to a computer lent to you, and which collections may be. */
  borrowedJobs(request: BorrowedJobsOf): Promise<BorrowedJobs>;
  /** A table's totals by day, worked out here or on a computer lent to you. */
  dailyTotals(request: DailyTotalsOf): Promise<DailyTotals>;
  /** Copy files into Imports/<name> on this computer and browse the new collection. */
  importFiles(request: ImportFiles): Promise<SpaceSummary>;
  /** Save a fixed selection as plain files or a detached collection. */
  saveTo(request: SaveTo): Promise<Saved>;
  createPublicShare(request: NewPublicShare): Promise<PublicShare>;
  listPublicShares(): Promise<PublicShare[]>;
  revokePublicShare(request: PublicShareRef): Promise<PublicShare>;
  publicManifest(request: PublicShareRef): Promise<PublicManifest>;
  publicSnapshot(request: PublicShareRef): Promise<Uint8Array>;
  publicSnapshotUrl(request: PublicShareRef): string;
  publicAuthChallenge(request: PublicAuthRequest): Promise<PublicChallenge>;
  publicAuthVerify(request: PublicAuthVerification): Promise<PublicSession>;
  publicQuery(request: PublicQuery): Promise<RowsResult>;
  /** A collection that views a folder where it is; nothing is copied. */
  viewInPlace(request: ViewInPlace): Promise<SpaceSummary>;
  /** Add selected original files to a collection without copying them. */
  addInPlaceFiles(request: AddInPlaceFiles): Promise<SpaceSummary>;
  /** Add a whole local folder to an existing file collection without copying it. */
  addInPlaceFolder(request: AddInPlaceFolder): Promise<SpaceSummary>;
  /** Read a folder viewed in place again now. */
  refreshSpace(request: SpaceRef): Promise<SpaceSummary>;
  /** One folder of a collection viewed in place, from its index. */
  listFiles(request: ListFiles): Promise<FileListing>;
  /** All of the owner's tags and their file and collection counts. */
  listTags(): Promise<TagSummary[]>;
  /** Everything carrying one tag, across collections. */
  listTagFiles(request: TagName): Promise<TagPage>;
  /** Add and remove tags on some files of one collection. */
  editTags(request: EditTags): Promise<Empty>;
  /** Mark files as favorites, or take that mark away. */
  setFavorite(request: SetFavorite): Promise<Empty>;
  /** Rename or merge a tag. */
  renameTag(request: RenameTag): Promise<Empty>;
  /** Remove a tag from every file. */
  deleteTag(request: TagName): Promise<Empty>;
  /** Whether tags are written to RAW files' Lightroom sidecars. */
  xmpSidecars(): Promise<XmpSidecars>;
  setXmpSidecars(request: XmpSidecars): Promise<XmpSidecars>;
  /** Save a collection's current filter as its own collection. */
  saveFilter(request: SaveFilter): Promise<SavedFilter>;
  updateFilter(request: UpdateFilter): Promise<SavedFilter>;
  listFilters(): Promise<SavedFilter[]>;
  listFilterFiles(request: FilterRef): Promise<FilterPage>;
  deleteFilter(request: FilterRef): Promise<Empty>;
  /** One file of a collection viewed in place, with all of a note's text. */
  readFile(request: FileRef): Promise<FileItem>;
  /** Save local Markdown or plain text to its source or a copy, with version checks. */
  saveTextFile(request: SaveTextFile): Promise<FileItem>;
  /** The owner's remembered save confirmations, which can be revoked in Settings. */
  listSaveConfirmations(): Promise<SavedConfirmation[]>;
  revokeSaveConfirmation(request: RevokeSaveConfirmation): Promise<SavedConfirmation[]>;
  /** A page of one CSV, TSV, Parquet or JSON file, read where it is. */
  readFileRows(request: ReadFileRows): Promise<RowsResult>;
  /** Open a folder viewed in place, or reveal one of its files, on this computer. */
  showFolder(request: ShowFolder): Promise<Empty>;
  /** Open an indexed local file with its default application on this computer. */
  openWith(request: FileRef): Promise<Empty>;
  /** Where the app reads a thumbnail or an original image, audio or video file. */
  fileUrl(kind: "thumb" | "original" | "preview", file: FileRef): string;
  listPlugins(): Promise<Plugin[]>;
  inspectPlugin(request: PluginFolder): Promise<Plugin>;
  installPlugin(request: InstallPlugin): Promise<Plugin>;
  /** One page of the plugin catalog as last read; never waits on the network. */
  browsePlugins(request: BrowsePlugins): Promise<PluginBrowse>;
  /** Read the plugin catalog now and install the updates that go in by themselves. */
  checkPlugins(): Promise<PluginCheck>;
  /** Add a catalog plugin, or update one, to an exact version. */
  installCatalogPlugin(request: CatalogPluginRef): Promise<Plugin>;
  setPluginEnabled(request: PluginSwitch): Promise<Plugin>;
  setPluginAutoUpdate(request: PluginSwitch): Promise<Plugin>;
  setPluginCollections(request: PluginCollections): Promise<Plugin>;
  setPluginNetwork(request: SetPluginNetwork): Promise<Plugin>;
  removePlugin(request: PluginRef): Promise<Plugin[]>;
  /** A collection's rows, read as the plugin; refused unless it may read them. */
  pluginRead(request: PluginRead): Promise<RowsResult>;
  listAccess(request?: ListAccess): Promise<AccessItem[]>;
  countReadsByOthers(request?: CountReadsByOthers): Promise<ReadsByOthers>;
  listAssistants(): Promise<Assistant[]>;
  /** Connect an assistant; the answer holds its token, shown this once. */
  connectAssistant(request: ConnectAssistant): Promise<AssistantConnected>;
  installAssistant(request: InstallAssistant): Promise<Empty>;
  setAssistantCollections(request: AssistantCollections): Promise<Assistant>;
  /** Allow or stop an assistant organizing collections it may read. */
  setAssistantOrganizing(request: AssistantOrganizing): Promise<Assistant>;
  undoAssistantOrganizing(request: UndoAssistantOrganizing): Promise<OrganizingUndone>;
  /** A new key for an assistant whose key was lost; the old one stops working. */
  renewAssistantKey(request: AssistantRef): Promise<AssistantConnected>;
  endAssistantAccess(request: AssistantRef): Promise<Assistant>;
  removeAssistant(request: AssistantRef): Promise<Assistant[]>;
}

/** A failed call: the node's error code and message, or `network`. */
export class OikomeError extends Error {
  readonly code: ErrorCode | "network";
  /** The HTTP status; 0 when the node could not be reached. */
  readonly status: number;
  /** For a failure written for people, which one (`invite_ended`), so the app words it in its language. */
  readonly reason?: string;
  /** The values the reason's sentence names. */
  readonly params: Record<string, string>;

  constructor(
    code: ErrorCode | "network",
    message: string,
    status: number,
    reason?: string,
    params: Record<string, string> = {},
  ) {
    super(message);
    this.name = "OikomeError";
    this.code = code;
    this.status = status;
    this.reason = reason;
    this.params = params;
  }
}

export interface HttpClientOptions {
  /** Origin of the node's web API; the page's own origin when omitted. */
  baseUrl?: string;
  /** The fetch to use; the global one when omitted. */
  fetch?: typeof fetch;
}

const ARROW_STREAM = "application/vnd.apache.arrow.stream";

/** `NodeClient` over the node's web API: `POST /api/<operation>`. */
export class HttpClient implements NodeClient {
  readonly #base: string;
  readonly #fetch: typeof fetch;

  constructor(options: HttpClientOptions = {}) {
    this.#base = options.baseUrl ?? "";
    this.#fetch = options.fetch ?? globalThis.fetch.bind(globalThis);
  }

  async #request(path: string, init?: RequestInit): Promise<Response> {
    let response: Response;
    try {
      response = await this.#fetch(`${this.#base}${path}`, {
        ...init,
        credentials: "same-origin",
      });
    } catch (e) {
      throw new OikomeError("network", e instanceof Error ? e.message : String(e), 0);
    }
    if (!response.ok) {
      let code: ErrorCode = "internal";
      let message = `the node answered ${response.status}`;
      let reason: string | undefined;
      let params: Record<string, string> = {};
      try {
        const error = (await response.json()) as ApiError;
        code = error.code;
        message = error.message;
        reason = error.reason;
        params = error.params ?? {};
      } catch {
        // Not a JSON error body.
      }
      throw new OikomeError(code, message, response.status, reason, params);
    }
    return response;
  }

  #post(operation: string, request: unknown): Promise<Response> {
    return this.#request(`/api/${operation}`, {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify(request ?? {}),
    });
  }

  async #json<T>(operation: string, request: unknown): Promise<T> {
    const response = await this.#post(operation, request);
    return (await response.json()) as T;
  }

  async #rows(response: Response): Promise<RowsResult> {
    const bytes = new Uint8Array(await response.arrayBuffer());
    return {
      table: tableFromIPC(bytes),
      truncated: response.headers.get("oikome-truncated") === "true",
    };
  }

  nodeInfo(): Promise<NodeInfo> {
    return this.#json("node_info", {});
  }

  createDevicePairing(request: NewDevicePairing): Promise<DevicePairing> {
    return this.#json("create_device_pairing", request);
  }

  devicePairing(request: DevicePairingRef): Promise<DevicePairing> {
    return this.#json("device_pairing", request);
  }

  listDevices(): Promise<Device[]> {
    return this.#json("list_devices", {});
  }

  removeDevice(request: DidRef): Promise<Empty> {
    return this.#json("remove_device", request);
  }

  renameNode(request: NodeName): Promise<NodeInfo> {
    return this.#json("rename_node", request);
  }

  listStatusIgnores(): Promise<StatusIgnore[]> {
    return this.#json("list_status_ignores", {});
  }

  ignoreStatus(request: StatusIgnore): Promise<StatusIgnore[]> {
    return this.#json("ignore_status", request);
  }

  unignoreStatus(request: StatusIgnoreRef): Promise<StatusIgnore[]> {
    return this.#json("unignore_status", request);
  }

  recoveryKey(): Promise<RecoveryKey> {
    return this.#json("recovery_key", {});
  }

  confirmRecoveryKey(): Promise<NodeInfo> {
    return this.#json("confirm_recovery_key", {});
  }

  listSpaces(): Promise<SpaceSummary[]> {
    return this.#json("list_spaces", {});
  }

  createSpace(request: NewSpace): Promise<SpaceSummary> {
    return this.#json("create_space", request);
  }

  dropSpace(request: DropSpace): Promise<Empty> {
    return this.#json("drop_space", request);
  }

  listTables(request: SpaceRef): Promise<TableSummary[]> {
    return this.#json("list_tables", request);
  }

  datasetProfile(request: SpaceRef): Promise<DatasetProfile> {
    return this.#json("dataset_profile", request);
  }

  fileAnalysis(request: SpaceRef): Promise<FileAnalysis> {
    return this.#json("file_analysis", request);
  }

  buildAnalysis(request: BuildAnalysis): Promise<FileAnalysis> {
    return this.#json("build_analysis", request);
  }

  removeAnalysisTable(request: AnalysisTableRef): Promise<FileAnalysis> {
    return this.#json("remove_analysis_table", request);
  }

  setAnalysisField(request: SetAnalysisField): Promise<FileAnalysis> {
    return this.#json("set_analysis_field", request);
  }

  setAnalysisType(request: SetAnalysisType): Promise<FileAnalysis> {
    return this.#json("set_analysis_type", request);
  }

  installExtension(request: ExtensionRef): Promise<ExtensionDownload> {
    return this.#json("install_extension", request);
  }

  analysisSummary(request: AnalysisTableRef): Promise<AnalysisSummary> {
    return this.#json("analysis_summary", request);
  }

  analysisChart(request: AnalysisChart): Promise<ChartResult> {
    return this.#json("analysis_chart", request);
  }

  analysisValues(request: AnalysisValues): Promise<string[]> {
    return this.#json("analysis_values", request);
  }

  saveAnalysisView(request: SaveAnalysisView): Promise<FileAnalysis> {
    return this.#json("save_analysis_view", request);
  }

  publishHomeChart(request: AnalysisViewRef): Promise<NodeInfo> {
    return this.#json("publish_home_chart", request);
  }

  removeAnalysisView(request: RemoveAnalysisView): Promise<FileAnalysis> {
    return this.#json("remove_analysis_view", request);
  }

  analyzeDataset(request: AnalyzeDataset): Promise<DatasetAnalysis> {
    return this.#json("analyze_dataset", request);
  }

  knowledgeStatus(request: SpaceRef): Promise<KnowledgeStatus> {
    return this.#json("knowledge_status", request);
  }

  prepareKnowledge(request: SpaceRef): Promise<KnowledgeStatus> {
    return this.#json("prepare_knowledge", request);
  }

  retryKnowledge(request: SpaceRef): Promise<KnowledgeStatus> {
    return this.#json("retry_knowledge", request);
  }

  knowledgePreview(request: SpaceRef): Promise<KnowledgeChunk[]> {
    return this.#json("knowledge_preview", request);
  }

  knowledgeChunks(request: KnowledgeChunksRequest): Promise<KnowledgeChunk[]> {
    return this.#json("knowledge_chunks", request);
  }

  setKnowledgeChunk(request: SetKnowledgeChunk): Promise<Empty> {
    return this.#json("set_knowledge_chunk", request);
  }

  retrievalTest(request: RetrievalTest): Promise<RetrievalResults> {
    return this.#json("retrieval_test", request);
  }

  installLance(): Promise<ExtensionDownload> {
    return this.#json("install_lance", {});
  }

  setKnowledgeModel(request: SetKnowledgeModel): Promise<KnowledgeStatus> {
    return this.#json("set_knowledge_model", request);
  }

  listModels(): Promise<EmbeddingModel[]> {
    return this.#json("list_models", {});
  }

  downloadModel(request: ModelRef): Promise<EmbeddingModel> {
    return this.#json("download_model", request);
  }

  removeModel(request: ModelRef): Promise<Empty> {
    return this.#json("remove_model", request);
  }

  knowledgeSkills(request: SpaceRef): Promise<SkillInfo[]> {
    return this.#json("knowledge_skills", request);
  }

  analysisProfile(request: SpaceRef): Promise<AnalysisProfile> {
    return this.#json("analysis_profile", request);
  }

  addExamples(): Promise<SpaceSummary[]> {
    return this.#json("add_examples", {});
  }

  listStorages(): Promise<StorageSummary[]> {
    return this.#json("list_storages", {});
  }

  addStorage(request: NewStorage): Promise<StorageSummary> {
    return this.#json("add_storage", request);
  }

  setDefaultStorage(request: DefaultStorage): Promise<StorageSummary[]> {
    return this.#json("set_default_storage", request);
  }

  removeStorage(request: StorageRef): Promise<StorageSummary[]> {
    return this.#json("remove_storage", request);
  }

  dropboxApp(): Promise<DropboxApp> {
    return this.#json("dropbox_app", {});
  }

  startDropbox(request: StartDropbox): Promise<DropboxSignIn> {
    return this.#json("start_dropbox", request);
  }

  finishDropbox(request: FinishDropbox): Promise<StorageSummary> {
    return this.#json("finish_dropbox", request);
  }

  googleApp(): Promise<GoogleApp> {
    return this.#json("google_app", {});
  }

  startGoogleDrive(request: StartGoogleDrive): Promise<GoogleSignIn> {
    return this.#json("start_google_drive", request);
  }

  setHomeCards(request: HomeCards): Promise<NodeInfo> {
    return this.#json("set_home_cards", request);
  }

  pinToHome(request: PinRef): Promise<NodeInfo> {
    return this.#json("pin_to_home", request);
  }

  unpinFromHome(request: PinRef): Promise<NodeInfo> {
    return this.#json("unpin_from_home", request);
  }

  listSources(): Promise<SourceSummary[]> {
    return this.#json("list_sources", {});
  }

  addSource(request: NewSource): Promise<SourceSummary> {
    return this.#json("add_source", request);
  }

  searchNotion(request: NotionSearch): Promise<NotionSearchItem[]> {
    return this.#json("search_notion", request);
  }

  searchNotionSource(request: SourceRef): Promise<NotionSearchItem[]> {
    return this.#json("search_notion_source", request);
  }

  addNotionSource(request: NewNotionSource): Promise<SourceSummary> {
    return this.#json("add_notion_source", request);
  }

  updateNotionSource(request: UpdateNotionSource): Promise<SourceSummary> {
    return this.#json("update_notion_source", request);
  }

  pullSource(request: SourceRef): Promise<SourceSummary> {
    return this.#json("pull_source", request);
  }

  pauseSource(request: PauseSource): Promise<SourceSummary> {
    return this.#json("pause_source", request);
  }

  setSourceEvery(request: SetSourceEvery): Promise<SourceSummary> {
    return this.#json("set_source_every", request);
  }

  listSourceRuns(request: SourceRef): Promise<SourceRun[]> {
    return this.#json("list_source_runs", request);
  }

  removeSource(request: SourceRef): Promise<SourceSummary[]> {
    return this.#json("remove_source", request);
  }

  convertSourceToFile(request: ConvertSource): Promise<ConvertedSource> {
    return this.#json("convert_source_to_file", request);
  }

  backupInfo(): Promise<BackupInfo> {
    return this.#json("backup_info", {});
  }

  setBackup(request: BackupSettings): Promise<BackupInfo> {
    return this.#json("set_backup", request);
  }

  turnOffBackup(): Promise<BackupInfo> {
    return this.#json("turn_off_backup", {});
  }

  listBackups(request: BackupPlaceRef): Promise<BackupItem[]> {
    return this.#json("list_backups", request);
  }

  backUpNow(): Promise<BackupInfo> {
    return this.#json("back_up_now", {});
  }

  checkBackup(): Promise<BackupInfo> {
    return this.#json("check_backup", {});
  }

  restoreFromBackup(request: RestoreBackup): Promise<RestoredBackup> {
    return this.#json("restore_from_backup", request);
  }

  showSourceFiles(request: SourceRef): Promise<Empty> {
    return this.#json("show_source_files", request);
  }

  findPlaces(): Promise<FoundPlace[]> {
    return this.#json("find_places", {});
  }

  listFolders(request: FolderRef = {}): Promise<FolderListing> {
    return this.#json("list_folders", request);
  }

  async readRows(request: ReadRows): Promise<RowsResult> {
    return this.#rows(await this.#post("read_rows", request));
  }

  async readRow(request: ReadRow): Promise<RowsResult> {
    return this.#rows(await this.#post("read_row", request));
  }

  search(request: Search): Promise<SearchResults> {
    return this.#json("search", request);
  }

  async runSql(request: RunSql): Promise<SqlResult> {
    const response = await this.#post("run_sql", request);
    if (response.headers.get("content-type")?.startsWith(ARROW_STREAM)) {
      return { kind: "rows", ...(await this.#rows(response)) };
    }
    return { kind: "done", ...((await response.json()) as SqlDone) };
  }

  listOwnSkills(): Promise<OwnSkill[]> {
    return this.#json("list_own_skills", {});
  }

  ownSkillDetail(request: SkillName): Promise<OwnSkillDetail> {
    return this.#json("own_skill_detail", request);
  }

  createSkill(request: NewSkill): Promise<OwnSkill> {
    return this.#json("create_skill", request);
  }

  inspectSkillSource(request: SkillSourcePath): Promise<SkillSourcePreview> {
    return this.#json("inspect_skill_source", request);
  }

  addSkillFrom(request: SkillSourcePath): Promise<OwnSkill> {
    return this.#json("add_skill_from", request);
  }

  saveSkillMd(request: SaveSkillMd): Promise<OwnSkillDetail> {
    return this.#json("save_skill_md", request);
  }

  setSkillEnabled(request: SetSkillEnabled): Promise<OwnSkill> {
    return this.#json("set_skill_enabled", request);
  }

  shareSkill(request: ShareSkill): Promise<OwnSkill> {
    return this.#json("share_skill", request);
  }

  setSkillDownload(request: SetSkillDownload): Promise<OwnSkill> {
    return this.#json("set_skill_download", request);
  }

  checkSkillDownload(request: SkillName): Promise<OwnSkill> {
    return this.#json("check_skill_download", request);
  }

  deleteSkill(request: SkillName): Promise<Empty> {
    return this.#json("delete_skill", request);
  }

  showSkillsFolder(request: ShowSkills): Promise<Empty> {
    return this.#json("show_skills_folder", request);
  }

  skillDownloadLink(request: SkillName): Promise<SkillTicket> {
    return this.#json("skill_download_link", request);
  }

  skillZipUrl(ticket: SkillTicket): string {
    return `${this.#base}${ticket.path}`;
  }

  contactSkills(request: ContactSkillsQuery): Promise<ContactSkills> {
    return this.#json("contact_skills", request);
  }

  previewContactSkill(request: ContactSkillRef): Promise<SkillPreview> {
    return this.#json("preview_contact_skill", request);
  }

  getContactSkill(request: GetContactSkill): Promise<OwnSkill> {
    return this.#json("get_contact_skill", request);
  }

  listContacts(): Promise<Contact[]> {
    return this.#json("list_contacts", {});
  }

  addContact(request: ContactInput): Promise<Contact> {
    return this.#json("add_contact", request);
  }

  renameContact(request: ContactInput): Promise<Contact> {
    return this.#json("rename_contact", request);
  }

  removeContact(request: DidRef): Promise<RemovedContact> {
    return this.#json("remove_contact", request);
  }

  shareSpace(request: ShareSpace): Promise<NewShare> {
    return this.#json("share_space", request);
  }

  listShares(request: ListShares = {}): Promise<Share[]> {
    return this.#json("list_shares", request);
  }

  revokeShare(request: ShareRef): Promise<RevokedShare> {
    return this.#json("revoke_share", request);
  }

  listGroups(): Promise<Group[]> {
    return this.#json("list_groups", {});
  }

  createGroup(request: NewGroup): Promise<Group> {
    return this.#json("create_group", request);
  }

  renameGroup(request: GroupRename): Promise<Group> {
    return this.#json("rename_group", request);
  }

  addGroupMembers(request: GroupMembers): Promise<Group> {
    return this.#json("add_group_members", request);
  }

  removeGroupMember(request: RemoveGroupMember): Promise<GroupChanged> {
    return this.#json("remove_group_member", request);
  }

  deleteGroup(request: DeleteGroup): Promise<GroupChanged> {
    return this.#json("delete_group", request);
  }

  shareWithGroup(request: ShareWithGroup): Promise<GroupShare> {
    return this.#json("share_with_group", request);
  }

  listGroupShares(request: ListShares = {}): Promise<GroupShare[]> {
    return this.#json("list_group_shares", request);
  }

  stopGroupShare(request: GroupShareRef): Promise<StoppedGroupShare> {
    return this.#json("stop_group_share", request);
  }

  listInvites(request: ListInvites = {}): Promise<InvitePage> {
    return this.#json("list_invites", request);
  }

  addInvite(request: InviteCode): Promise<Invite> {
    return this.#json("add_invite", request);
  }

  acceptInvite(request: AcceptInvite): Promise<AcceptedInvite> {
    return this.#json("accept_invite", request);
  }

  declineInvite(request: InviteRef): Promise<Empty> {
    return this.#json("decline_invite", request);
  }

  clearEndedInvites(): Promise<Empty> {
    return this.#json("clear_ended_invites", {});
  }

  lending(): Promise<Lending> {
    return this.#json("lending", {});
  }

  setLending(request: SetLending): Promise<LendingSaved> {
    return this.#json("set_lending", request);
  }

  network(): Promise<Network> {
    return this.#json("network", {});
  }

  setNetwork(request: SetNetwork): Promise<Network> {
    return this.#json("set_network", request);
  }

  listBorrowed(): Promise<Borrowed[]> {
    return this.#json("list_borrowed", {});
  }

  stopBorrowing(request: BorrowedRef): Promise<Borrowed[]> {
    return this.#json("stop_borrowing", request);
  }

  useBorrowed(request: UseBorrowed): Promise<Borrowed[]> {
    return this.#json("use_borrowed", request);
  }

  borrowedJobs(request: BorrowedJobsOf): Promise<BorrowedJobs> {
    return this.#json("borrowed_jobs", request);
  }

  dailyTotals(request: DailyTotalsOf): Promise<DailyTotals> {
    return this.#json("daily_totals", request);
  }

  importFiles(request: ImportFiles): Promise<SpaceSummary> {
    return this.#json("import_files", request);
  }

  saveTo(request: SaveTo): Promise<Saved> {
    return this.#json("save_to", request);
  }

  createPublicShare(request: NewPublicShare): Promise<PublicShare> {
    return this.#json("create_public_share", request);
  }

  listPublicShares(): Promise<PublicShare[]> {
    return this.#json("list_public_shares", {});
  }

  revokePublicShare(request: PublicShareRef): Promise<PublicShare> {
    return this.#json("revoke_public_share", request);
  }

  async publicManifest(request: PublicShareRef): Promise<PublicManifest> {
    const response = await this.#request(`/public/${request.id}/manifest.json`);
    return (await response.json()) as PublicManifest;
  }

  async publicSnapshot(request: PublicShareRef): Promise<Uint8Array> {
    const response = await this.#request(this.publicSnapshotUrl(request));
    return new Uint8Array(await response.arrayBuffer());
  }

  publicSnapshotUrl(request: PublicShareRef): string {
    return `${this.#base}/public/${request.id}/snapshot.zip`;
  }

  async publicAuthChallenge(request: PublicAuthRequest): Promise<PublicChallenge> {
    const response = await this.#request(`/public/${request.id}/challenge`, {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify(request),
    });
    return (await response.json()) as PublicChallenge;
  }

  async publicAuthVerify(request: PublicAuthVerification): Promise<PublicSession> {
    const response = await this.#request(`/public/${request.id}/verify`, {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify(request),
    });
    return (await response.json()) as PublicSession;
  }

  async publicQuery(request: PublicQuery): Promise<RowsResult> {
    const response = await this.#request(`/public/${request.id}/query`, {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify(request),
    });
    return this.#rows(response);
  }

  viewInPlace(request: ViewInPlace): Promise<SpaceSummary> {
    return this.#json("view_in_place", request);
  }

  addInPlaceFiles(request: AddInPlaceFiles): Promise<SpaceSummary> {
    return this.#json("add_in_place_files", request);
  }

  addInPlaceFolder(request: AddInPlaceFolder): Promise<SpaceSummary> {
    return this.#json("add_in_place_folder", request);
  }

  refreshSpace(request: SpaceRef): Promise<SpaceSummary> {
    return this.#json("refresh_space", request);
  }

  listFiles(request: ListFiles): Promise<FileListing> {
    return this.#json("list_files", request);
  }

  listTags(): Promise<TagSummary[]> {
    return this.#json("list_tags", {});
  }

  listTagFiles(request: TagName): Promise<TagPage> {
    return this.#json("list_tag_files", request);
  }

  editTags(request: EditTags): Promise<Empty> {
    return this.#json("edit_tags", request);
  }

  setFavorite(request: SetFavorite): Promise<Empty> {
    return this.#json("set_favorite", request);
  }

  renameTag(request: RenameTag): Promise<Empty> {
    return this.#json("rename_tag", request);
  }

  deleteTag(request: TagName): Promise<Empty> {
    return this.#json("delete_tag", request);
  }

  xmpSidecars(): Promise<XmpSidecars> {
    return this.#json("xmp_sidecars", {});
  }

  setXmpSidecars(request: XmpSidecars): Promise<XmpSidecars> {
    return this.#json("set_xmp_sidecars", request);
  }

  saveFilter(request: SaveFilter): Promise<SavedFilter> {
    return this.#json("save_filter", request);
  }

  updateFilter(request: UpdateFilter): Promise<SavedFilter> {
    return this.#json("update_filter", request);
  }

  listFilters(): Promise<SavedFilter[]> {
    return this.#json("list_filters", {});
  }

  listFilterFiles(request: FilterRef): Promise<FilterPage> {
    return this.#json("list_filter_files", request);
  }

  deleteFilter(request: FilterRef): Promise<Empty> {
    return this.#json("delete_filter", request);
  }

  readFile(request: FileRef): Promise<FileItem> {
    return this.#json("read_file", request);
  }

  saveTextFile(request: SaveTextFile): Promise<FileItem> {
    return this.#json("save_text_file", request);
  }

  listSaveConfirmations(): Promise<SavedConfirmation[]> {
    return this.#json("list_save_confirmations", {});
  }

  revokeSaveConfirmation(request: RevokeSaveConfirmation): Promise<SavedConfirmation[]> {
    return this.#json("revoke_save_confirmation", request);
  }

  async readFileRows(request: ReadFileRows): Promise<RowsResult> {
    return this.#rows(await this.#post("read_file_rows", request));
  }

  showFolder(request: ShowFolder): Promise<Empty> {
    return this.#json("show_folder", request);
  }

  openWith(request: FileRef): Promise<Empty> {
    return this.#json("open_with", request);
  }

  fileUrl(kind: "thumb" | "original" | "preview", file: FileRef): string {
    const path = file.path.split("/").map(encodeURIComponent).join("/");
    return `${this.#base}/files/${kind}/${encodeURIComponent(file.space)}/${path}`;
  }

  listPlugins(): Promise<Plugin[]> {
    return this.#json("list_plugins", {});
  }

  inspectPlugin(request: PluginFolder): Promise<Plugin> {
    return this.#json("inspect_plugin", request);
  }

  installPlugin(request: InstallPlugin): Promise<Plugin> {
    return this.#json("install_plugin", request);
  }

  browsePlugins(request: BrowsePlugins): Promise<PluginBrowse> {
    return this.#json("browse_plugins", request);
  }

  checkPlugins(): Promise<PluginCheck> {
    return this.#json("check_plugins", {});
  }

  installCatalogPlugin(request: CatalogPluginRef): Promise<Plugin> {
    return this.#json("install_catalog_plugin", request);
  }

  setPluginEnabled(request: PluginSwitch): Promise<Plugin> {
    return this.#json("set_plugin_enabled", request);
  }

  setPluginAutoUpdate(request: PluginSwitch): Promise<Plugin> {
    return this.#json("set_plugin_auto_update", request);
  }

  setPluginCollections(request: PluginCollections): Promise<Plugin> {
    return this.#json("set_plugin_collections", request);
  }

  setPluginNetwork(request: SetPluginNetwork): Promise<Plugin> {
    return this.#json("set_plugin_network", request);
  }

  removePlugin(request: PluginRef): Promise<Plugin[]> {
    return this.#json("remove_plugin", request);
  }

  async pluginRead(request: PluginRead): Promise<RowsResult> {
    return this.#rows(await this.#post("plugin_read", request));
  }

  listAssistants(): Promise<Assistant[]> {
    return this.#json("list_assistants", {});
  }

  connectAssistant(request: ConnectAssistant): Promise<AssistantConnected> {
    return this.#json("connect_assistant", request);
  }

  installAssistant(request: InstallAssistant): Promise<Empty> {
    return this.#json("install_assistant", request);
  }

  setAssistantCollections(request: AssistantCollections): Promise<Assistant> {
    return this.#json("set_assistant_collections", request);
  }

  setAssistantOrganizing(request: AssistantOrganizing): Promise<Assistant> {
    return this.#json("set_assistant_organizing", request);
  }

  undoAssistantOrganizing(request: UndoAssistantOrganizing): Promise<OrganizingUndone> {
    return this.#json("undo_assistant_organizing", request);
  }

  renewAssistantKey(request: AssistantRef): Promise<AssistantConnected> {
    return this.#json("renew_assistant_key", request);
  }

  endAssistantAccess(request: AssistantRef): Promise<Assistant> {
    return this.#json("end_assistant_access", request);
  }

  removeAssistant(request: AssistantRef): Promise<Assistant[]> {
    return this.#json("remove_assistant", request);
  }

  listAccess(request: ListAccess = {}): Promise<AccessItem[]> {
    return this.#json("list_access", request);
  }

  countReadsByOthers(request: CountReadsByOthers = {}): Promise<ReadsByOthers> {
    return this.#json("count_reads_by_others", request);
  }
}
