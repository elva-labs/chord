import { Channel, invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { downloadDir, homeDir, join } from "@tauri-apps/api/path";
import { Image } from "@tauri-apps/api/image";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { writeImage, writeText } from "@tauri-apps/plugin-clipboard-manager";
import { open as openDialog, save as saveDialog } from "@tauri-apps/plugin-dialog";
import {
  openUrl as openWithSystem,
  revealItemInDir,
} from "@tauri-apps/plugin-opener";
import { playChime } from "$lib/chime";

/**
 * The one place the frontend talks to the Rust core.
 *
 * Everything else in `src/lib` is pure or renders; this module is the seam. It
 * exists as an interface rather than as scattered `invoke` calls for two
 * reasons: the shape of the core is worth stating in one place, and the
 * end-to-end tests can stand a fake behind it and drive the terminal for real
 * without emulating Tauri's internals.
 */

export * from "$lib/coreTypes";
import {
  ACCOUNT_CHANGED,
  type SessionsHeldChanges,
  type SessionsHeldRead,
  type AboutInfo,
  type AccountApproved,
  type AccountDeleted,
  type AccountEverywhere,
  type AccountExportProgress,
  type AccountExported,
  type AccountKeyJoin,
  type AccountKeySaid,
  type AccountMachine,
  type AccountMachineRemoved,
  type AccountNewKeyMade,
  type WindowRecordsRead,
  type AccountOverview,
  type AccountPlanMachine,
  type AccountSignOut,
  type AnyhowFile,
  type BrowserConsoleEntry,
  type BrowserRequest,
  type BrowserSnapshot,
  type By,
  type ChangedFile,
  type ChatsFolder,
  type ClientsNews,
  type CloneJob,
  type ConductAsking,
  type ConductCancel,
  type ConductRequest,
  type ContinueChecks,
  type ContinueOutcome,
  type ContinueProgress,
  type ContinueUndone,
  type ContinueWaitingRun,
  type Core,
  type DetectReport,
  type DiffRequest,
  type FileContent,
  type FileDiff,
  type FileInfo,
  type FileText,
  type FileWritten,
  type GoalChanged,
  type GoalCleared,
  type GoingOn,
  type GrepResult,
  type HarnessDescriptor,
  type HarnessModels,
  type HookStatus,
  type HostingState,
  type IdleStopped,
  type InstalledAgent,
  type IntegratedEvent,
  type IntegratedEventBody,
  type IntegratedHistory,
  type IntegratedImage,
  type IntegratedPoints,
  type IntegratedPreview,
  type IntegratedRunsOn,
  type IntegratedSentNow,
  type IntegratedSnapshot,
  type IntegratedStarted,
  type IntegratedWentBack,
  type LimitsTold,
  type ManifestChecked,
  type ManifestHarness,
  type Media,
  type MovedBack,
  type MovedHere,
  type NameRequest,
  type NamedProfile,
  type NotesKept,
  type NotifyRequest,
  type PluginHeardEvent,
  type PluginHearsEvent,
  type PluginMarkEvent,
  type PluginNoticeEvent,
  type PluginNotifyEvent,
  type PluginOpenUrlEvent,
  type PluginPaletteEvent,
  type PluginSectionEvent,
  type PluginSendEvent,
  type PluginSource,
  type PluginStartEvent,
  type PluginStateEvent,
  type PluginTellEvent,
  type PluginViewDataEvent,
  type PluginViewEvent,
  type PresentRequest,
  type Process,
  type ProjectInfo,
  type PtyEnd,
  type PtySize,
  type PtySized,
  type RelayMachines,
  type MachineChanges,
  type RemoteDaemon,
  type RemoteDirs,
  type RemoteState,
  type ReviewTargets,
  type RunAllowance,
  type RunState,
  type ReviewAttempt,
  type RunWaiver,
  type RunningEntry,
  type StopPreview,
  SIGNED_OUT,
  type SecretRequest,
  type SecretsChanged,
  type SessionEnded,
  type SessionEvent,
  type SessionGoal,
  type SessionIdentified,
  type SessionStoreChanged,
  type SessionStoreUpdateOutcome,
  type Settings,
  type SettingsRequest,
  type Setup,
  type ShowRequest,
  type SignInOutcome,
  type Spawned,
  type StoredSessionStore,
  type StoredSettings,
  type TakenWork,
  type Team,
  type TeamProblem,
  type TerminalRequest,
  type SettledRow,
  type Transcript,
  type TranscriptListing,
  type TreeRead,
  type UserStyles,
  type Worktree,
  type QrCode,
} from "$lib/coreTypes";

/**
 * Normalises whatever the channel hands us into bytes.
 *
 * Tauri sends `InvokeResponseBody::Raw` over the raw IPC path, and the exact
 * JavaScript shape is not something the docs pin down: it can arrive as an
 * ArrayBuffer, as a typed array, or as a plain array of numbers depending on
 * the platform's IPC transport. Accepting all three costs a few lines and
 * removes a class of platform-specific bug.
 */
export function toBytes(payload: unknown): Uint8Array {
  if (payload instanceof Uint8Array) return payload;
  if (payload instanceof ArrayBuffer) return new Uint8Array(payload);
  if (ArrayBuffer.isView(payload)) {
    const view = payload as ArrayBufferView;
    return new Uint8Array(view.buffer, view.byteOffset, view.byteLength);
  }
  if (Array.isArray(payload)) return Uint8Array.from(payload as number[]);
  return new Uint8Array();
}

const tauriCore: Core = {
  reviewerStatus: (project, context) => invoke("reviewer_status", { project, context }),
  reviewerConfigure: (project, change) => invoke("reviewer_configure", { project, change }),
  reviewerServices: (project) => invoke("reviewer_services", { project }),
  reviewerServiceAdd: (project, service, key) => invoke("reviewer_service_add", { project, service, key }),
  reviewerServiceChange: (project, id, service, key, removeKey) =>
    invoke("reviewer_service_change", { project, id, service, key, removeKey }),
  reviewerServiceRemove: (project, id) => invoke("reviewer_service_remove", { project, id }),
  harnesses: (path) => invoke<HarnessDescriptor[]>("agent_harnesses", { path: path ?? null }),
  detect: (agent) => invoke<DetectReport>("agent_detect", { id: agent }),
  setupChecks: (fresh, path) => invoke<Setup>("setup_checks", { fresh: fresh ?? false, path: path ?? null }),
  manifestHarnesses: (path) => invoke<ManifestHarness[]>("manifest_harnesses", { path: path ?? null }),
  manifestHarnessSet: (file, on, hash, path) => invoke<void>("manifest_harness_set", { file, on, hash, path: path ?? null }),
  manifestHarnessRemove: (file, hash, path) => invoke<void>("manifest_harness_remove", { file, hash, path: path ?? null }),
  manifestFolder: () => invoke<string>("manifest_folder"),
  manifestCheck: (fields, replaces, today) =>
    invoke<ManifestChecked>("manifest_check", { fields, replaces, today }),
  manifestWrite: (file, text, hash, previous) =>
    invoke<void>("manifest_write", { file, text, hash, previous }),
  manifestUndo: (file, hash, previous) => invoke<void>("manifest_undo", { file, hash, previous }),
  welcomeContinue: (motion, answered) =>
    invoke("welcome_continue", { motion: motion ?? false, answered: answered ?? false }),
  welcomeShow: () => invoke("welcome_show"),
  aboutOpen: () => invoke("about_open"),
  aboutInfo: () => invoke<AboutInfo>("about_info"),

  createProject: (path, name) => invoke<{ path: string; taken: boolean }>("create_project", { path, name }),

  async pickProject(place) {
    const chosen = await openDialog({
      directory: true,
      multiple: false,
      title: place === undefined ? "Open project" : "Where to put it",
      defaultPath: place === "" ? await homeDir() : place,
    });
    return typeof chosen === "string" ? chosen : null;
  },

  async pickFiles() {
    const chosen = await openDialog({ multiple: true, title: "Attach files" });
    if (chosen === null) return [];
    return Array.isArray(chosen) ? chosen : [chosen];
  },

  async pickSavePath(name) {
    const chosen = await saveDialog({
      title: "Save image",
      defaultPath: await join(await downloadDir(), name),
    });
    return typeof chosen === "string" ? chosen : null;
  },

  copyFile: (from, to) => invoke<void>("copy_file", { from, to }),

  projectInfo: async (path) => {
    const answer = await invoke<ProjectInfo | { projectInfoError: string }>("project_info", { path });
    if ("projectInfoError" in answer) throw Object.assign(new Error(answer.projectInfoError), { kind: "projectInfo" });
    return answer;
  },

  async setWindowTitle(title) {
    await getCurrentWindow().setTitle(title);
  },

  openUrl: (url) => openWithSystem(url),

  async windowControl(action) {
    const window = getCurrentWindow();
    if (action === "minimize") await window.minimize();
    else if (action === "maximize") await window.toggleMaximize();
    else await window.close();
  },

  openAppMenu: () => invoke("app_menu"),
  controlsCentre: (centre) => invoke("controls_centre", { centre }),
  emojiPalette: () => invoke("emoji_palette"),
  async cursorInWindow() {
    const at = await invoke<[number, number] | null>("cursor_in_window");
    return at === null ? null : { x: at[0], y: at[1] };
  },
  async onFullScreen(handler) {
    return listen<boolean>("full_screen", (event) => handler(event.payload));
  },

  async setBadge(count) {
    await getCurrentWindow().setBadgeCount(count === null ? undefined : count);
  },

  notify: (title, body, id) => invoke("notice_show", { id, title, body }),
  unnotify: (id) => invoke("notice_clear", { id }),
  async onNoticeClicked(handler) {
    return listen<string>("notice_clicked", (event) => handler(event.payload));
  },
  async onWindowFocus(handler) {
    return getCurrentWindow().onFocusChanged((event) => handler(event.payload));
  },

  async chime() {
    playChime();
  },

  async spawn(options, onOutput) {
    const channel = new Channel<unknown>();
    channel.onmessage = (message) => onOutput(toBytes(message));
    return invoke<Spawned>("pty_spawn", { ...options, onOutput: channel });
  },

  async spawnShell(options, onOutput) {
    const channel = new Channel<unknown>();
    channel.onmessage = (message) => onOutput(toBytes(message));
    return invoke<string>("pty_shell", { ...options, onOutput: channel });
  },
  ptyDetach: (id) => invoke<void>("pty_detach", { id }),
  async ptyReattach(id, onOutput) {
    const channel = new Channel<unknown>();
    channel.onmessage = (message) => onOutput(toBytes(message));
    return (await invoke<PtyEnd | null>("pty_reattach", { id, onOutput: channel })) ?? null;
  },

  integratedStart: (options) =>
    invoke<IntegratedStarted>("integrated_start", { ...options }),
  integratedTrustStatus: (options) => invoke("integrated_trust_status", { ...options }),
  integratedTrust: (options) => invoke<void>("integrated_trust", { ...options }),
  signIn: (options) => invoke<SignInOutcome>("sign_in", { ...options }),
  signInCancel: (id) => invoke<boolean>("sign_in_cancel", { id }),
  integratedSend: (id, message, text, images, answering, sender, userRequest) =>
    invoke<void>("integrated_send", { id, message, text, userRequest, images: images ?? [], answering: answering ?? [], ...(sender === undefined ? {} : { sender }) }),
  integratedInterrupt: (id) => invoke<void>("integrated_interrupt", { id }),
  integratedSendNow: (id) => invoke<IntegratedSentNow>("integrated_send_now", { id }),
  integratedWithdraw: (id, message) => invoke<void>("integrated_withdraw", { id, message }),
  integratedRun: (id, command, text, offered) => invoke<void>("integrated_run", { id, command, text, offered }),
  integratedStopCommand: (id, command) => invoke<void>("integrated_stop_command", { id, command }),
  integratedCompact: (id, instructions) =>
    invoke<void>("integrated_compact", { id, instructions: instructions ?? null }),
  integratedReview: (id, target) => invoke<void>("integrated_review", { id, target }),
  integratedMcpApp: (id, token, action) => invoke("integrated_mcp_app", { id, token, action }),
  integratedSignIn: (id, server) => invoke<string>("integrated_sign_in", { id, server }),
  integratedAnswer: (id, request, choice, message, mark) =>
    invoke<void>("integrated_answer", {
      id,
      request,
      choice,
      message: message ?? null,
      mark: mark ?? null,
    }),
  integratedReply: (id, request, answers, mark) =>
    invoke<void>("integrated_reply", { id, request, answers, mark: mark ?? null }),
  integratedConfigure: (id, settings) =>
    invoke<IntegratedRunsOn>("integrated_configure", {
      id,
      model: settings.model ?? null,
      mode: settings.mode ?? null,
      ...(settings.policy ? { policy: settings.policy } : {}),
      effort: settings.effort ?? null,
      readsOnly: settings.readsOnly ?? null,
      ...(settings.agent === undefined ? {} : { agent: settings.agent }),
    }),
  integratedSnapshot: (id) => invoke<IntegratedSnapshot>("integrated_snapshot", { id }),
  historyLineage: (options) => invoke<string[]>("history_lineage", { ...options }),
  settleRow: (agent, project, session, byHand) => invoke<SettledRow>("settle_row", { agent, project, session, byHand }),
  integratedHistory: (options) =>
    invoke<IntegratedHistory | null>("integrated_history", { ...options }),
  historyImages: (of, refs) => invoke<(IntegratedImage | null)[]>("history_images", { ...of, refs }),
  installedAgents: (project, account) =>
    invoke<InstalledAgent[]>("installed_agents", { project, account }),
  harnessModels: (agent, project, configDir) => invoke<HarnessModels>("harness_models", { agent, project, configDir }),
  harnessProfiles: (agent, project, configDir) => invoke<NamedProfile[]>("harness_profiles", { agent, project, configDir }),
  accountsHere: (agent, project, accounts) => invoke<string[]>("accounts_here", { agent, project, accounts }),
  accountLimits: (options) =>
    invoke<Extract<IntegratedEventBody, { type: "limits" }> | LimitsTold | null>("account_limits", { ...options }),
  refreshLimits: (options) => invoke<LimitsTold | null>("refresh_limits", { ...options }),
  integratedRewindPoints: (id) => invoke<IntegratedPoints>("integrated_rewind_points", { id }),
  integratedRewindPreview: (id, message) =>
    invoke<IntegratedPreview>("integrated_rewind_preview", { id, message }),
  integratedRewind: (id, message, what) =>
    invoke<IntegratedWentBack>("integrated_rewind", {
      id,
      message,
      conversation: what.conversation,
      files: what.files,
    }),
  integratedRewindUndo: (id) => invoke<IntegratedWentBack>("integrated_rewind_undo", { id }),
  integratedHeld: (options) => invoke<boolean>("integrated_held", { ...options }),
  integratedStop: (id) => invoke<void>("integrated_stop", { id }),
  async onIntegratedEvent(handler) {
    return listen<IntegratedEvent>("integrated_event", (event) =>
      handler(event.payload),
    );
  },

  write: (id, data) => invoke("pty_write", { id, data }),
  resize: (id, cols, rows, active = false) =>
    invoke<PtySize | null>("pty_resize", { id, cols, rows, active }),
  async onPtySized(handler) {
    return listen<PtySized>("pty_sized", (event) => handler(event.payload));
  },
  kill: (id) => invoke("pty_kill", { id }),
  ptyCwd: (id) => invoke<string | null>("pty_cwd", { id }),
  ptyProcesses: (id) => invoke<Process[]>("pty_processes", { id }),
  stopProcess: (id, pid) => invoke<void>("pty_stop_process", { id, pid }),
  pluginSources: () => invoke<PluginSource[]>("plugin_sources"),
  pluginAdd: (location, reference) =>
    invoke<PluginSource>("plugin_add", { location, reference }),
  pluginFetch: (id) => invoke<PluginSource>("plugin_fetch", { id }),
  pluginRemove: (id) => invoke<void>("plugin_remove", { id }),
  pluginCheck: (id) => invoke<string | null>("plugin_check", { id }),
  pluginUpdate: (id) => invoke<PluginSource>("plugin_update", { id }),
  pluginEnable: (id, name, on) =>
    invoke<PluginSource>("plugin_enable", { id, name, on }),
  pluginProjects: (paths, picked, profiles) => invoke<void>("plugin_projects", { paths, picked, profiles }),
  async onPluginState(handler) {
    return listen<PluginStateEvent>("plugin_state", (event) =>
      handler(event.payload),
    );
  },
  async onPluginSection(handler) {
    return listen<PluginSectionEvent>("plugin_section", (event) =>
      handler(event.payload),
    );
  },
  async onPluginNotice(handler) {
    return listen<PluginNoticeEvent>("plugin_notice", (event) =>
      handler(event.payload),
    );
  },
  async onPluginNotify(handler) {
    return listen<PluginNotifyEvent>("plugin_notify", (event) =>
      handler(event.payload),
    );
  },
  async onPluginMark(handler) {
    return listen<PluginMarkEvent>("plugin_mark", (event) =>
      handler(event.payload),
    );
  },
  async onPluginOpenUrl(handler) {
    return listen<PluginOpenUrlEvent>("plugin_open_url", (event) =>
      handler(event.payload),
    );
  },
  async onPluginHears(handler) {
    return listen<PluginHearsEvent>("plugin_hears", (event) =>
      handler(event.payload),
    );
  },
  pluginAction: (request) => invoke<void>("plugin_action", { ...request }),
  async onPluginPalette(handler) {
    return listen<PluginPaletteEvent>("plugin_palette", (event) =>
      handler(event.payload),
    );
  },
  pluginPalettePick: (request) =>
    invoke<void>("plugin_palette_pick", { ...request }),
  async onPluginView(handler) {
    return listen<PluginViewEvent>("plugin_view", (event) =>
      handler(event.payload),
    );
  },
  async onPluginViewData(handler) {
    return listen<PluginViewDataEvent>("plugin_view_data", (event) =>
      handler(event.payload),
    );
  },
  pluginViewMessage: (request) =>
    invoke<void>("plugin_view_message", { ...request }),
  async onPluginStart(handler) {
    return listen<PluginStartEvent>("plugin_start", (event) =>
      handler(event.payload),
    );
  },
  async onPluginSend(handler) {
    return listen<PluginSendEvent>("plugin_send", (event) =>
      handler(event.payload),
    );
  },
  pluginSent: (project, request, outcome) =>
    invoke<void>("plugin_sent", { project, request, outcome }),
  async onPluginTell(handler) {
    return listen<PluginTellEvent>("plugin_tell", (event) =>
      handler(event.payload),
    );
  },
  pluginTold: (project, request, outcome) =>
    invoke<void>("plugin_told", { project, request, outcome }),
  async onPluginHeard(handler) {
    return listen<PluginHeardEvent>("plugin_heard", (event) =>
      handler(event.payload),
    );
  },
  pluginSessionsTold: (project, sessions) =>
    invoke<string[]>("plugin_sessions_told", { project, sessions }),
  pluginStartSettled: (project, request, started) =>
    invoke<void>("plugin_start_settled", { project, request, started }),

  async onSessionEnded(handler) {
    return listen<SessionEnded>("session_ended", (event) =>
      handler(event.payload),
    );
  },

  async onSessionIdentified(handler) {
    return listen<SessionIdentified>("session_identified", (event) =>
      handler(event.payload),
    );
  },

  async onSessionEvent(handler) {
    return listen<SessionEvent>("session_event", (event) =>
      handler(event.payload),
    );
  },
  async onShowRequest(handler) {
    return listen<ShowRequest>("show_request", (event) =>
      handler(event.payload),
    );
  },
  async onPresentRequest(handler) {
    return listen<PresentRequest>("present_request", (event) =>
      handler(event.payload),
    );
  },
  notesKept: (project, token, page) => invoke<NotesKept>("notes_kept", { project, token, page }),
  notesBriefing: (project, token) => invoke<string | null>("notes_briefing", { project, token }),
  notesForget: (project, tokens) => invoke<void>("notes_forget", { project, tokens }),
  runEnd: (project, token) => invoke<boolean>("run_end", { project, token }),
  teamsInUse: (project) => invoke<Team[]>("teams_in_use", { project }),
  teamCheck: (project, draft, editing, folders) =>
    invoke<TeamProblem[]>("team_check", { project, draft, editing, folders }),
  reviewNext: (project, token, held = false, retry = false) => invoke<ReviewAttempt | null>("review_next", { project, token, held, retry }),
  runState: (project, token) => invoke<RunState | null>("run_state", { project, token }),
  runWaive: (project, token, gate, reason, seen) =>
    invoke<RunWaiver>("run_waive", { project, token, gate, reason, seen }),
  runAllowRound: (project, token, gate, seen) =>
    invoke<RunAllowance[]>("run_allow_round", { project, token, gate, seen }),
  async onRunChanged(handler) {
    return listen<{ lead: string }>("run_changed", (event) => handler(event.payload));
  },
  usageTokens: (project) => invoke<Record<string, string>>("usage_tokens", { project }),
  usageLog: (project, token, entry, transcript) =>
    invoke<void>("usage_log", { project, token, entry, transcript: transcript ?? null }),
  goingOn: (options) => invoke<GoingOn>("going_on", { ...options }),
  readMedia: (path) => invoke<Media>("read_media", { path }),
  keepMedia: (files, project) =>
    invoke<(string | null)[]>("keep_media", { files, project }),
  forgetMedia: (files) => invoke<void>("forget_media", { files }),
  mediaGone: (files) => invoke<boolean[]>("media_gone", { files }),
  readDocumentImage: (root, document, file) =>
    invoke<Media>("read_document_image", { root, document, file }),
  fetchWebImage: (address) => invoke<Media>("fetch_web_image", { address }),
  fileInfo: (path) => invoke<FileInfo>("file_info", { path }),
  pageFilesBase: (page) => invoke<string>("page_files_base", { page }),
  checkPageFile: (page, file) =>
    invoke<{ mime: string; size: number }>("check_page_file", { page, file }),
  pageRecovery: () => invoke("page_recovery"),
  pageWatch: (document, revision, live, snapshot, images) => invoke("page_watch", { document, revision, live, snapshot, images }),
  pageBeat: (document) => invoke("page_beat", { document }),
  pageFrame: (html, drawing) => invoke<string>("page_frame", { html, drawing: drawing ?? null }),
  pageAnyhow: (page, root) =>
    invoke<{ folder: string[]; files: AnyhowFile[] }>("page_anyhow", { page, root }),
  pageFilesAnyhow: (page, root, shown) =>
    invoke<{ base: string; files: AnyhowFile[] }>("page_files_anyhow", { page, root, shown }),
  forgetPageFrame: (address) => invoke<void>("forget_page_frame", { address }),
  forgetPageFiles: (base) => invoke<void>("forget_page_files", { base }),
  async onDiffRequest(handler) {
    return listen<DiffRequest>("diff_request", (event) =>
      handler(event.payload),
    );
  },
  setSelection: (project, selection) =>
    invoke<void>("set_selection", { project, selection }),
  async onTerminalRequest(handler) {
    return listen<TerminalRequest>("terminal_request", (event) =>
      handler(event.payload),
    );
  },
  async onNotifyRequest(handler) {
    return listen<NotifyRequest>("notify_request", (event) =>
      handler(event.payload),
    );
  },
  async onNameRequest(handler) {
    return listen<NameRequest>("name_request", (event) =>
      handler(event.payload),
    );
  },
  async onConductRequest(handler) {
    return listen<ConductRequest>("conduct_request", (event) =>
      handler(event.payload),
    );
  },
  async onConductReceipt(handler) {
    return listen<{ id: string; read: boolean }>("conduct_receipt", (event) => handler(event.payload));
  },
  async onConductCancel(handler) {
    return listen<ConductCancel>("conduct_cancel", (event) =>
      handler(event.payload),
    );
  },
  conductAnswer: (id, cwd, content, error) =>
    invoke<void>("conduct_answer", { id, cwd, content, error }),
  conductAsking: (id, cwd, asking, question, request, received) =>
    invoke<import("./coreTypes").ConductClaim>("conduct_asking", { id, cwd, asking, question, request, received }),
  async onConductAsking(handler) {
    return listen<ConductAsking>("conduct_asking", (event) =>
      handler(event.payload),
    );
  },
  async onBrowserRequest(handler) {
    return listen<BrowserRequest>("browser_request", (event) =>
      handler(event.payload),
    );
  },
  browserAnswer: (id, cwd, content, error) =>
    invoke<void>("browser_answer", { id, cwd, content, error }),
  async onSettingsRequest(handler) {
    return listen<SettingsRequest>("settings_request", (event) =>
      handler(event.payload),
    );
  },
  settingsAnswer: (id, cwd, content, error) =>
    invoke<void>("settings_answer", { id, cwd, content, error }),
  async onSecretRequest(handler) {
    return listen<SecretRequest>("secret_request", (event) => handler(event.payload));
  },
  async onSecretCancel(handler) {
    return listen<{ id: string }>("secret_cancel", (event) => handler(event.payload));
  },
  async onSecretsChanged(handler) {
    return listen<SecretsChanged>("secrets_changed", (event) => handler(event.payload));
  },
  secretGive: (id, cwd, value) => invoke<void>("secret_give", { id, cwd, value }),
  secretForget: (cwd, session, name) => invoke<void>("secret_forget", { cwd, session, name }),
  secretNames: (cwd) => invoke<Record<string, string[]>>("secret_names", { cwd }),
  secretSwap: (cwd, session, text) =>
    invoke<{ text: string; names: string[] }>("secret_swap", { cwd, session, text }),
  worktreeAdd: (project, name, accounts) =>
    invoke<string>("worktree_add", { project, name, accounts }),
  takeWork: (from, into, name, uncommitted, message) =>
    invoke<TakenWork>("take_work", { from, into, name, uncommitted, message }),
  orchestratorDir: () => invoke<string>("orchestrator_dir"),
  chatsDir: () => invoke<ChatsFolder>("chats_dir"),
  worktrees: (project, names) => invoke<Worktree[]>("worktrees", { project, names }),
  worktreeRemove: (project, name, accounts) =>
    invoke<void>("worktree_remove", { project, name, accounts }),

  async onOpenSettings(handler) {
    return listen("open_settings", () => handler());
  },
  settingsGet: () => invoke<StoredSettings>("settings_get"),
  settingsSet: (change) => invoke<Settings>("settings_set", { change }),
  settingsHandOver: (held) => invoke<StoredSettings>("settings_hand_over", { held }),
  async onHarnessesChanged(handler) {
    return listen("harnesses_changed", () => handler());
  },
  async onSettingsChanged(handler) {
    return listen<Settings>("settings_changed", (event) =>
      handler(event.payload),
    );
  },
  async onSettingsMissing(handler) {
    return listen("settings_missing", () => handler());
  },
  sessionLogin: (project, request) => invoke("session_login", { project, request }),
  sessionLoginsCapture: (project, accounts) => invoke("session_logins_capture", { project, accounts }),
  windowRecordsRead: () => invoke<WindowRecordsRead>("window_records_read"),
  windowRecordsWrite: (write) => invoke<void>("window_records_write", { write }),
  sessionStoreGet: (project) =>
    invoke<StoredSessionStore>("session_store_get", { project }),
  sessionStoreHandOver: (project, held) =>
    invoke<StoredSessionStore>("session_store_hand_over", { project, held }),
  sessionStoreUpdate: (project, change, baseVersion) =>
    invoke<SessionStoreUpdateOutcome>("session_store_update", { project, change, baseVersion }),
  async onSessionStoreChanged(handler) {
    return listen<SessionStoreChanged>("session_store_changed", (event) =>
      handler(event.payload),
    );
  },
  goalSet: (target, objective, budget) =>
    invoke<SessionGoal>("goal_set", { ...target, session: target.session ?? null, objective, budget: budget ?? null }),
  goalClear: (target, generation) =>
    invoke<boolean>("goal_clear", { ...target, session: target.session ?? null, generation }),
  goalPause: (target, generation) =>
    invoke<SessionGoal>("goal_pause", { ...target, session: target.session ?? null, generation }),
  goalResume: (target, generation) =>
    invoke<SessionGoal>("goal_resume", { ...target, session: target.session ?? null, generation }),
  goalBudget: (target, generation, budget) =>
    invoke<SessionGoal>("goal_budget", { ...target, session: target.session ?? null, generation, budget }),
  async onGoalChanged(handler) {
    return listen<GoalChanged>("goal_changed", (event) => handler(event.payload));
  },
  async onGoalCleared(handler) {
    return listen<GoalCleared>("goal_cleared", (event) => handler(event.payload));
  },
  stylesGet: () => invoke<UserStyles>("styles_get"),
  stylesSet: (css) => invoke<UserStyles>("styles_set", { css }),
  async onStylesChanged(handler) {
    return listen<UserStyles>("user_styles_changed", (event) =>
      handler(event.payload),
    );
  },
  accountOverview: () => invoke<AccountOverview>("account_overview"),
  accountSignIn: () => invoke<AccountOverview>("account_sign_in"),
  accountSignInCancel: () => invoke<void>("account_sign_in_cancel"),
  accountSignOut: () => invoke<AccountSignOut>("account_sign_out"),
  accountSignOutEverywhere: () => invoke<AccountEverywhere>("account_sign_out_everywhere"),
  accountDelete: (login) => invoke<AccountDeleted>("account_delete", { login }),
  accountExport: (day) => invoke<AccountExported | null>("account_export", { day }),
  accountExportCancel: () => invoke<void>("account_export_cancel"),
  async onAccountExportProgress(handler) {
    return listen<AccountExportProgress>("account_export_progress", (event) => handler(event.payload));
  },
  accountMachines: () => invoke<AccountMachine[]>("account_machines"),
  accountMachineRemove: (id) => invoke<AccountMachineRemoved>("account_machine_remove", { id }),
  accountMachineRename: (name, id) => invoke<AccountMachine[] | null>("account_machine_rename", { name, id: id ?? null }),
  accountSwitch: (part, on) => invoke<AccountOverview>("account_switch", { part, on }),
  accountSessionsHere: (rows, projects) => invoke<void>("account_sessions_here", { rows, projects }),
  notificationPresent: (project) => invoke<boolean | null>("notification_present", { project }),
  sessionsHeld: (host, projects) => invoke("sessions_held", { host, projects }),
  sessionsHeldResume: (project, token) => invoke("sessions_held_resume", { project, token }),
  relayScreen: (runs) => invoke("relay_screen", { runs }),
  sessionsHeldOpen: (project, token, open) => invoke("sessions_held_open", { project, token, open }),
  sessionsHeldSeen: (project, token, turn, requests) => invoke<void>("sessions_held_seen", { project, token, turn, requests }),
  sessionsHeldUnread: (project, token) => invoke<void>("sessions_held_unread", { project, token }),
  closeIdleChild: (token, conversation, run, remoteStarter) => invoke<boolean>("close_idle_child", { token, conversation, run, remoteStarter }),
  stopChild: (project, conversation, starter) => invoke<boolean>("stop_child", { project, conversation, starter }),
  onChildStopped: handler => listen<import("$lib/coreTypes").SessionHereRow>("child_stopped", event => handler(event.payload)),
  sessionsHeldRead: (project, token, turn) => invoke<void>("sessions_held_read", { project, token, turn }),
  async onSessionsHeldUnread(handler) { return listen<{ token: string; host?: string }>("sessions_held_unread", (event) => handler(event.payload)); },
  async onSessionsHeldRead(handler) {
    return listen<SessionsHeldRead>("sessions_held_read", (event) => handler(event.payload));
  },
  async onSessionsHeld(handler) {
    return listen<SessionsHeldChanges>("sessions_held", (event) => handler(event.payload));
  },
  accountSessionsGone: (tokens) => invoke<void>("account_sessions_gone", { tokens }),
  accountContinueChecks: (token, folders, into, account, now) =>
    invoke<ContinueChecks>("account_continue_checks", { token, folders, into, account, now: now === true }),
  accountContinue: (choice, attempt) => invoke<ContinueOutcome>("account_continue", { choice, attempt }),
  accountContinueCancel: (attempt) => invoke<void>("account_continue_cancel", { attempt }),
  async onAccountContinueProgress(handler) {
    return listen<ContinueProgress>("account_continue_progress", (event) => handler(event.payload));
  },
  accountContinueClaim: (token) => invoke<ContinueOutcome>("account_continue_claim", { token }),
  accountContinueUndo: (token) => invoke<ContinueUndone>("account_continue_undo", { token }),
  accountContinueForget: (token) => invoke<void>("account_continue_forget", { token }),
  accountMovedHere: () => invoke<MovedHere[]>("account_moved_here"),
  accountMoveBack: (token) => invoke<MovedBack>("account_move_back", { token }),
  accountMovedBackTold: (token) => invoke<void>("account_moved_back_told", { token }),
  accountStayHere: (token) => invoke<void>("account_stay_here", { token }),
  sessionHold: (project, request) => invoke("session_hold", { project, request }),
  sessionTakeIn: (host, request) => invoke("session_take_in", { host, request }),
  sessionMoveBack: (host, token, claim) => invoke("session_move_back", { host, token, claim }),
  sessionTakeBack: (token) => invoke("session_take_back", { token }),
  sessionStartHereAnyway: (token) => invoke("session_start_here_anyway", { token }),
  accountContinueWaiting: () => invoke<ContinueWaitingRun[]>("account_continue_waiting"),
  accountChoose: (side, kept) => invoke<AccountOverview>("account_choose", { side, kept }),
  accountApprove: (kind, id, digest) =>
    invoke<AccountApproved>("account_approve", { kind, id, digest }),
  accountDecline: (kind, id, digest) =>
    invoke<AccountOverview>("account_decline", { kind, id, digest }),
  accountReopen: (kind, id, digest) =>
    invoke<AccountOverview>("account_reopen", { kind, id, digest }),
  accountMetDismiss: (kind, id) => invoke<AccountOverview>("account_met_dismiss", { kind, id }),
  accountKeptRemove: (kind, id) => invoke<AccountOverview>("account_kept_remove", { kind, id }),
  accountKeptWriteBack: (kind, id) => invoke<AccountOverview>("account_kept_write_back", { kind, id }),
  accountKeyShow: (password) => invoke<string | null>("account_key_show", { password }),
  accountKeyFirstShow: (password) => invoke<string | null>("account_key_first_show", { password }),
  accountKeySave: (first, password) => invoke<boolean>("account_key_save", { first, password }),
  accountKeyCopy: (password) => invoke<boolean>("account_key_copy", { password }),
  accountKeyCopyEnd: () => invoke<void>("account_key_copy_end"),
  async onAccountKeySaid(handler) {
    return listen<AccountKeySaid>("account_key_said", (event) => handler(event.payload));
  },
  accountKeyKept: () => invoke<AccountOverview>("account_key_kept"),
  accountJoinKey: (key) => invoke<AccountKeyJoin>("account_join_key", { key }),
  accountPairStart: () => invoke<AccountOverview>("account_pair_start"),
  accountPairCancel: () => invoke<AccountOverview>("account_pair_cancel"),
  accountReset: () => invoke<AccountOverview>("account_reset"),
  accountRequestApprove: (pairing, code) =>
    invoke<AccountOverview>("account_request_approve", { pairing, code }),
  accountRequestNotMe: (pairing) => invoke<AccountOverview>("account_request_not_me", { pairing }),
  accountAnswerDismiss: (pairing) => invoke<AccountOverview>("account_answer_dismiss", { pairing }),
  qrCode: (text) => invoke<QrCode | null>("qr_code", { text }),
  accountPhoneStart: () => invoke<AccountOverview>("account_phone_start"),
  accountPhoneCancel: (pairing) => invoke<AccountOverview>("account_phone_cancel", { pairing }),
  accountPhoneAdd: (pairing, digits, password) =>
    invoke<AccountOverview | null>("account_phone_add", { pairing, digits, password }),
  accountPhoneNotMe: (pairing) => invoke<AccountOverview>("account_phone_not_me", { pairing }),
  accountNewKeyPlan: () => invoke<AccountPlanMachine[]>("account_new_key_plan"),
  accountNewKeyMake: (takeOut) => invoke<AccountNewKeyMade>("account_new_key_make", { takeOut }),
  async onAccountChanged(handler) {
    return listen<AccountOverview>(ACCOUNT_CHANGED, (event) => handler(event.payload));
  },
  takeOpened: () => invoke<string[]>("take_opened"),
  async onOpenRequested(handler) {
    return listen("open_requested", () => handler());
  },

  browserOpen: (url, owner, agent = false) =>
    invoke<BrowserSnapshot>("browser_open", { url, owner, agent }),
  browserFocus: (owner) =>
    invoke<BrowserSnapshot>("browser_focus", { owner }),
  browserCloseOwner: (owner) =>
    invoke<BrowserSnapshot>("browser_close_owner", { owner }),
  browserClose: (id) => invoke<BrowserSnapshot>("browser_close", { id }),
  browserActivate: (id) => invoke<BrowserSnapshot>("browser_activate", { id }),
  browserNavigate: (id, address) =>
    invoke<void>("browser_navigate", { id, address }),
  browserBack: (id) => invoke<void>("browser_back", { id }),
  browserForward: (id) => invoke<void>("browser_forward", { id }),
  browserReload: (id) => invoke<void>("browser_reload", { id }),
  browserHome: (id) => invoke<void>("browser_home", { id }),
  browserPlace: (x, y, width, height) =>
    invoke<void>("browser_place", { x, y, width, height }),
  browserHide: () => invoke<void>("browser_hide"),
  browserTabs: () => invoke<BrowserSnapshot>("browser_tabs"),
  async onBrowserTabs(handler) {
    return listen<BrowserSnapshot>("browser_tabs", (event) =>
      handler(event.payload),
    );
  },
  browserKeys: (chords) => invoke<void>("browser_keys", { chords }),
  async onBrowserFocused(handler) {
    return listen("browser_focused", () => handler());
  },
  browserSnapshot: (id) => invoke<string>("browser_snapshot", { id }),
  browserClick: (id, ref) => invoke<void>("browser_click", { id, ref }),
  browserType: (id, ref, text, submit) =>
    invoke<void>("browser_type", { id, ref, text, submit }),
  browserConsole: (id) =>
    invoke<BrowserConsoleEntry[]>("browser_console", { id }),
  browserPresent: (id, owner, token, cwd) => invoke<void>("browser_present", { id, owner, token, cwd }),
  browserScreenshot: (id) => invoke<string>("browser_screenshot", { id }),
  browserEval: (id, script) => invoke<string>("browser_eval", { id, script }),

  async onFileDrag(handler) {
    return getCurrentWebview().onDragDropEvent((event) => {
      const drag = event.payload;
      if (drag.type === "leave") {
        handler({ type: "leave" });
        return;
      }
      // Tauri reports physical pixels; the DOM thinks in CSS pixels.
      const scale = window.devicePixelRatio || 1;
      const x = drag.position.x / scale;
      const y = drag.position.y / scale;
      if (drag.type === "drop")
        handler({ type: "drop", paths: drag.paths, x, y });
      else handler({ type: "over", x, y });
    });
  },

  transcripts: (project, agent, configDir) =>
    invoke<Transcript[]>("sessions_list", { project, agent, configDir }),
  transcriptsMany: (projects, agent, configDir) =>
    invoke<TranscriptListing[]>("sessions_list_many", {
      projects,
      agent,
      configDir,
    }),
  sessionTitle: (agent, id, configDir) =>
    invoke<string | null>("session_title", { agent, id, configDir }),

  hookStatus: (project, accounts) =>
    invoke<HookStatus>("hook_status", { project, accounts }),
  hookStatusMany: (projects, accounts) =>
    invoke<(HookStatus | null)[]>("hook_status_many", { projects, accounts }),
  hookInstall: (project, accounts) =>
    invoke<HookStatus>("hook_install", { project, accounts }),
  hookUninstall: (project, accounts) =>
    invoke<HookStatus>("hook_uninstall", { project, accounts }),

  gitStatus: (root) => invoke<ChangedFile[]>("git_status", { root }),
  gitReviewTargets: (root) => invoke<ReviewTargets>("git_review_targets", { root }),
  gitFiles: (root) => invoke<string[]>("git_files", { root }),
  gitTree: (root, statusSince, filesSince, all) =>
    invoke<TreeRead>("git_tree", { root, statusSince, filesSince, all }),
  gitGrep: (root, query, scope) =>
    invoke<GrepResult>("git_grep", { root, query, scope }),
  gitDiff: (root, file) => invoke<FileDiff>("git_diff", { root, file }),
  gitRangeStatus: (root, range) => invoke<ChangedFile[]>("git_range_status", { root, range }),
  gitRangeDiff: (root, range, file) => invoke<FileDiff>("git_range_diff", { root, range, file }),
  gitContent: (root, file) =>
    invoke<FileContent>("git_content", { root, file }),
  gitWatch: (root) => invoke("git_watch", { root }),

  async onGitChanged(handler) {
    return listen<string>("git_changed", (event) => handler(event.payload));
  },
  watchShown: (project, files) => invoke("watch_shown", { project, files }),
  async onShownChanged(handler) {
    return listen<string[]>("shown_changed", (event) =>
      handler(event.payload),
    );
  },
  fileRead: (root, file) => invoke<FileText>("file_read", { root, file }),
  fileWrite: (root, file, text, stamp, overwrite = false) =>
    invoke<FileWritten>("file_write", { root, file, text, stamp, overwrite }),
  pathRename: (root, from, to) => invoke<void>("path_rename", { root, from, to }),
  pathDelete: (root, path) => invoke<void>("path_delete", { root, path }),
  revealPath: (path) => revealItemInDir(path),
  copyText: (text) => writeText(text),
  async copyImage(rgba, width, height) {
    await writeImage(await Image.new(rgba, width, height));
  },
  setUnsaved: (unsaved) => invoke("leave_unsaved", { unsaved }),
  setRunning: (running) => invoke("leave_running", { running }),
  async onLeaveRequested(handler) {
    return listen<{ kind: "window" | "quit"; generation: number }>("leave_requested", (event) =>
      handler(event.payload),
    );
  },
  leaveHeard: (generation) => invoke("leave_heard", { generation }),
  leaveConfirmed: (kind) => invoke("leave_confirmed", { kind }),
  async onAppEnding(handler) {
    return listen("app_ending", () => handler());
  },
  async onMenuAction(handler) {
    return listen<string>("menu_action", (event) => handler(event.payload));
  },
  menuKeys: (table) => invoke("menu_keys", { table }),
  menuEnabled: (state) => invoke("menu_enabled", { state }),
  menuText: (state) => invoke("menu_text", { state }),

  cloneHome: homeDir,
  cloneAvailable: (path) => invoke("clone_repository", { path, request: { op: "available" } }),
  cloneKnown: (path, open) => invoke("clone_repository", { path, request: { op: "known", open } }),
  cloneParse: (path, address) => invoke("clone_repository", { path, request: { op: "parse", address } }),
  cloneCheck: (machine, address, parent) => invoke("clone_repository", { path: parent || machine, request: { op: "check", address } }),
  cloneTrust: (machine, key, parent) => invoke("clone_repository", { path: parent || machine, request: { ...key, op: "trust" } }),
  cloneTarget: (path, name, url) => invoke("clone_repository", { path, request: { op: "target", name, url } }),
  cloneStart: (path, name, url, subpath) => invoke("clone_repository", { path, request: { op: "start", name, url, subpath } }),
  cloneJobs: (path) => invoke("clone_repository", { path, request: { op: "jobs" } }),
  cloneCancel: (path, id) => invoke("clone_repository", { path, request: { op: "cancel", id } }),
  clonePublicKey: (path) => invoke("clone_repository", { path, request: { op: "publicKey" } }),
  cloneMakeKey: (path) => invoke("clone_repository", { path, request: { op: "makeKey" } }),
  onCloneProgress: (handler) => listen<CloneJob>("clone_progress", (event) => handler(event.payload)),
  remoteDirs: (host, path) => invoke<RemoteDirs>("remote_dirs", { host, path }),
  machineLists: () => invoke("machine_lists"),
  onMachineListsChanged: (handler) => listen<MachineChanges>("machine_lists_changed", (event) => handler(event.payload)),
  relayMachines: () => invoke<RelayMachines>("relay_machines"),
  relayLook: () => invoke<void>("relay_look"),
  relayOpen: (device) => invoke<{ host: string; version: string; canCreateProject: boolean }>("relay_open", { device }),
  relayUpdate: (device) => invoke<{ updated?: string; current?: string; desktop?: true }>("relay_update", { device }),
  async onRelayChanged(handler) {
    return listen("relay_changed", () => handler());
  },
  hostingState: () => invoke<HostingState>("hosting_state"),
  hostingSet: (open, owner) => invoke<void>("hosting_set", { open, owner }),
  hostingKeepAwake: (on, owner) => invoke<void>("hosting_keep_awake", { on, owner }),
  hostingDisconnect: (device) => invoke<void>("hosting_disconnect", { device }),
  async onHostingChanged(handler) {
    return listen("hosting_changed", () => handler());
  },
  remoteDisconnect: (host) => invoke<void>("remote_disconnect", { host }),
  remoteRetry: (host) => invoke<void>("remote_retry", { host }),
  remoteStopChecked: (host, confirmed) => invoke<StopPreview | null>("remote_stop_checked", { host, confirmed }),
  remoteStopSessions: (host) => invoke<void>("remote_stop_sessions", { host }),
  remoteRestart: (host) => invoke<void>("remote_restart", { host }),
  remoteRetire: (host) => invoke<boolean>("remote_retire", { host }),
  remoteDaemons: () => invoke<RemoteDaemon[]>("remote_daemons"),
  async onRemoteDaemon(handler) {
    return listen<RemoteDaemon>("remote_daemon", (event) => handler(event.payload));
  },
  remoteStates: () => invoke<RemoteState[]>("remote_states"),
  async onRemoteState(handler) {
    return listen<RemoteState>("remote_state", (event) => handler(event.payload));
  },
  async onIdleStopped(handler) {
    return listen<IdleStopped>("idle_stopped", (event) => handler(event.payload));
  },
  async onPtyTruncated(handler) {
    return listen<{ id: string }>("pty_truncated", (event) => handler(event.payload.id));
  },
  remoteRunning: (host) => invoke<RunningEntry[]>("remote_running", { host }),
  remoteClient: () => invoke<By>("remote_client"),
  async onPhoneProject(handler) {
    const off = await listen<string>("phone_project_opened", (event) => handler(event.payload));
    for (const path of await invoke<string[]>("phone_opened_projects").catch(() => [])) handler(path);
    return off;
  },
  async onStarted(handler) {
    return listen<RunningEntry>("started", (event) => handler(event.payload));
  },
  async onClients(handler) {
    return listen<ClientsNews>("clients", (event) => handler(event.payload));
  },
};

/** What the app does when there is no core behind it: say so, do nothing. */
const detachedCore: Core = {
  reviewerStatus: async () => ({ supported: false }),
  reviewerServices: async () => [],
  reviewerConfigure: async () => { throw new Error("No core to choose a reviewer."); },
  reviewerServiceAdd: async () => { throw new Error("No core to add a reviewer."); },
  reviewerServiceChange: async () => { throw new Error("No core to edit a reviewer."); },
  reviewerServiceRemove: async () => { throw new Error("No core to remove a reviewer."); },
  async harnesses() {
    return [];
  },
  async detect(agent) {
    return { id: agent, path: null, caps: null, fromLoginShell: false };
  },
  async setupChecks() {
    return { checks: [], fromLoginShell: false };
  },
  async manifestHarnesses() {
    return [];
  },
  async manifestHarnessSet() {
    throw new Error("no core to turn the harness on with");
  },
  async manifestHarnessRemove() {
    throw new Error("no core to remove the harness with");
  },
  async manifestFolder() {
    throw new Error("no core to show the folder with");
  },
  async manifestCheck() {
    throw new Error("no core to check the manifest with");
  },
  async manifestWrite() {
    throw new Error("no core to write the manifest with");
  },
  async manifestUndo() {
    throw new Error("no core to take the manifest back with");
  },
  async welcomeContinue() {},
  async welcomeShow() {},
  async aboutOpen() {},
  async aboutInfo() {
    return { version: "", os: "", arch: "", commit: null, osVersion: null, run: "", updateRun: null };
  },
  async pickProject() {
    return null;
  },
  async pickFiles() {
    return [];
  },
  async pickSavePath() {
    return null;
  },
  async copyFile() {
    throw new Error("no core to copy it with");
  },
  async projectInfo(path) {
    return { path, name: path, repository: null, isGit: false };
  },
  async setWindowTitle() {},
  async openUrl() {},
  async windowControl() {},
  async openAppMenu() {},
  async controlsCentre() {},
  async emojiPalette() {},
  async cursorInWindow() {
    return null;
  },
  async onFullScreen() {
    return () => {};
  },
  async setBadge() {},
  async notify() {},
  async unnotify() {},
  async onNoticeClicked() {
    return () => {};
  },
  async onWindowFocus() {
    return () => {};
  },
  async chime() {},
  async spawn() {
    throw new Error("not connected to Chord's core");
  },
  async spawnShell() {
    throw new Error("not connected to Chord's core");
  },
  async ptyDetach() {},
  async ptyReattach() {
    throw new Error("not connected to Chord's core");
  },
  async integratedStart() {
    throw new Error("not connected to Chord's core");
  },
  async integratedTrustStatus() { throw new Error("not connected to Chord’s core"); },
  async integratedTrust() {
    throw new Error("not connected to Chord's core");
  },
  async signIn() {
    throw new Error("not connected to Chord's core");
  },
  async signInCancel() {
    return false;
  },
  async integratedSend() {
    throw new Error("not connected to Chord's core");
  },
  async integratedInterrupt() {},
  async integratedSendNow(): Promise<IntegratedSentNow> {
    throw new Error("not connected to Chord's core");
  },
  async integratedWithdraw() {
    throw new Error("not connected to Chord's core");
  },
  async integratedRun() {
    throw new Error("not connected to Chord's core");
  },
  async integratedStopCommand() {},
  async integratedCompact() {},
  async integratedReview() {
    throw new Error("not connected to Chord's core");
  },
  async integratedMcpApp() { throw new Error("App unavailable"); },
  async integratedSignIn() {
    throw new Error("not connected to Chord's core");
  },
  async integratedAnswer() {},
  async integratedReply() {},
  async integratedConfigure() {
    return { model: null, mode: null, effort: null };
  },
  async integratedSnapshot() {
    throw new Error("not connected to Chord's core");
  },
  async integratedHistory() {
    return null;
  },
  async historyImages() {
    throw new Error("not connected to Chord's core");
  },
  async installedAgents() {
    return [];
  },
  async harnessModels() {
    throw new Error("not connected to Chord's core");
  },
  async harnessProfiles() {
    return [];
  },
  async accountsHere(_agent, _project, accounts) {
    return Object.keys(accounts);
  },
  async accountLimits() {
    return null;
  },
  async refreshLimits() {
    return null;
  },
  async integratedRewindPoints() {
    return { points: [], why: null };
  },
  async integratedRewindPreview(): Promise<IntegratedPreview> {
    throw new Error("not connected to Chord's core");
  },
  async integratedRewind(): Promise<IntegratedWentBack> {
    throw new Error("not connected to Chord's core");
  },
  async integratedRewindUndo(): Promise<IntegratedWentBack> {
    throw new Error("not connected to Chord's core");
  },
  async integratedHeld() {
    return false;
  },
  async integratedStop() {},
  async onIntegratedEvent() {
    return () => {};
  },
  async write() {},
  async resize() {
    return null;
  },
  async onPtySized() {
    return () => {};
  },
  async kill() {},
  async ptyProcesses() {
    return [];
  },
  async stopProcess() {},
  async pluginSources() {
    return [];
  },
  async pluginAdd() {
    throw new Error("no core");
  },
  async pluginFetch() {
    throw new Error("no core");
  },
  async pluginRemove() {},
  async pluginCheck() {
    return null;
  },
  async pluginUpdate() {
    throw new Error("no core");
  },
  async pluginEnable() {
    throw new Error("no core");
  },
  async pluginProjects() {},
  async onPluginState() {
    return () => {};
  },
  async onPluginSection() {
    return () => {};
  },
  async onPluginNotice() {
    return () => {};
  },
  async onPluginNotify() {
    return () => {};
  },
  async onPluginMark() {
    return () => {};
  },
  async onPluginOpenUrl() {
    return () => {};
  },
  async onPluginHears() {
    return () => {};
  },
  async pluginAction() {
    throw new Error("no core");
  },
  async onPluginPalette() {
    return () => {};
  },
  async pluginPalettePick() {
    throw new Error("no core");
  },
  async onPluginView() {
    return () => {};
  },
  async onPluginViewData() {
    return () => {};
  },
  async pluginViewMessage() {
    throw new Error("no core");
  },
  async onPluginStart() {
    return () => {};
  },
  async onPluginSend() {
    return () => {};
  },
  async pluginSent() {},
  async onPluginTell() {
    return () => {};
  },
  async pluginTold() {},
  async onPluginHeard() {
    return () => {};
  },
  async pluginSessionsTold() {
    return [];
  },
  async pluginStartSettled() {},
  async ptyCwd() {
    return null;
  },
  async onSessionEnded() {
    return () => {};
  },
  async onSessionIdentified() {
    return () => {};
  },
  async onSessionEvent() {
    return () => {};
  },
  async onShowRequest() {
    return () => {};
  },
  async onPresentRequest() {
    return () => {};
  },
  async notesKept() {
    return { standing: 0, brief: false, open: 0, page: null };
  },
  async notesBriefing() {
    return null;
  },
  async notesForget() {},
  async runEnd() {
    return false;
  },
  async teamsInUse() {
    return [];
  },
  async teamCheck() {
    return [];
  },
  async reviewNext() { return null; },
  async runState() {
    return null;
  },
  async runWaive() {
    throw new Error("not connected to Chord's core");
  },
  async runAllowRound() {
    throw new Error("not connected to Chord's core");
  },
  async onRunChanged() {
    return () => {};
  },
  async usageTokens() { return {}; },
  async usageLog() {},
  async historyLineage() { return []; },
  async settleRow() { throw new Error("no core"); },
  async goingOn() {
    return { context: null, idle: null, goesOn: false, briefing: null, missing: false };
  },
  async readMedia() {
    throw new Error("no core");
  },
  async keepMedia() {
    throw new Error("no core");
  },
  async forgetMedia() {},
  async mediaGone(files) {
    return files.map(() => false);
  },
  async readDocumentImage() {
    throw new Error("no core");
  },
  async fetchWebImage() {
    throw new Error("no core");
  },
  async fileInfo() {
    throw new Error("no core");
  },
  async pageFilesBase() {
    throw new Error("no core");
  },
  async checkPageFile() {
    throw new Error("no core");
  },
  pageRecovery: async () => ["", null],
  pageWatch: async () => {},
  pageBeat: async () => {},
  async pageFrame() {
    throw new Error("no core");
  },
  async pageAnyhow() {
    throw new Error("no core");
  },
  async pageFilesAnyhow() {
    throw new Error("no core");
  },
  async forgetPageFrame() {},
  async forgetPageFiles() {},
  async onDiffRequest() {
    return () => {};
  },
  async setSelection() {},
  async onTerminalRequest() {
    return () => {};
  },
  async onNotifyRequest() {
    return () => {};
  },
  async onNameRequest() {
    return () => {};
  },
  async onConductRequest() {
    return () => {};
  },
  async onConductReceipt() {
    return () => {};
  },
  async onConductCancel() {
    return () => {};
  },
  async conductAnswer() {},
  async conductAsking() {},
  async onConductAsking() {
    return () => {};
  },
  async onBrowserRequest() {
    return () => {};
  },
  async browserAnswer() {},
  async onSettingsRequest() {
    return () => {};
  },
  async settingsAnswer() {},
  async onSecretRequest() {
    return () => {};
  },
  async onSecretCancel() {
    return () => {};
  },
  async onSecretsChanged() {
    return () => {};
  },
  async secretGive() {
    throw new Error("no core");
  },
  async secretForget() {},
  async secretNames() {
    return {};
  },
  async secretSwap(_cwd, _session, text) {
    return { text, names: [] };
  },
  async worktreeAdd() {
    throw new Error("no core");
  },
  async takeWork() {
    throw new Error("no core");
  },
  async orchestratorDir() {
    throw new Error("no core");
  },
  // With no core there is no folder, and nothing wrong to say of it.
  async chatsDir() {
    return { dir: "", foreign: [] };
  },
  async worktrees() {
    return [];
  },
  async worktreeRemove() {
    throw new Error("no core");
  },
  async onFileDrag() {
    return () => {};
  },
  async onOpenSettings() {
    return () => {};
  },
  async settingsGet() {
    throw new Error("no core");
  },
  async settingsSet() {
    throw new Error("no core");
  },
  async settingsHandOver() {
    throw new Error("no core");
  },
  async onHarnessesChanged() { return () => {}; },
  async onSettingsChanged() {
    return () => {};
  },
  async sessionLogin() { throw new Error("no core"); },
  async sessionLoginsCapture() { throw new Error("no core"); },
  async sessionStoreGet() {
    throw new Error("no core");
  },
  async sessionStoreHandOver() {
    throw new Error("no core");
  },
  async sessionStoreUpdate() {
    throw new Error("no core");
  },
  async onSessionStoreChanged() {
    return () => {};
  },
  async goalSet() {
    throw new Error("no core");
  },
  async goalClear() {
    throw new Error("no core");
  },
  async goalPause() {
    throw new Error("no core");
  },
  async goalResume() {
    throw new Error("no core");
  },
  async goalBudget() {
    throw new Error("no core");
  },
  async onGoalChanged() {
    return () => {};
  },
  async onGoalCleared() {
    return () => {};
  },
  async stylesGet() {
    throw new Error("no core");
  },
  async stylesSet() {
    throw new Error("no core");
  },
  async onStylesChanged() {
    return () => {};
  },
  async accountOverview() {
    return SIGNED_OUT;
  },
  async accountSignIn() {
    throw new Error("no core to sign in with");
  },
  async accountSignInCancel() {},
  async accountSignOut() {
    return { outcome: "signedOut", removed: false, revoked: false };
  },
  async accountSignOutEverywhere() {
    throw new Error("no core");
  },
  async accountDelete() {
    throw new Error("no core");
  },
  async accountExport() {
    throw new Error("no core");
  },
  async accountExportCancel() {},
  async onAccountExportProgress() {
    return () => {};
  },
  async accountMachines() {
    return [];
  },
  async accountMachineRemove() {
    throw new Error("no core");
  },
  async accountMachineRename() {
    throw new Error("no core");
  },
  async accountSwitch() {
    throw new Error("no core");
  },
  async accountSessionsHere() {},
  async accountSessionsGone() {},
  async notificationPresent() { return null; },
  async sessionsHeld() { return { rows: [] }; },
  async sessionsHeldResume() { throw new Error("not connected to Chord's core"); },
  async relayScreen() {},
  async sessionsHeldOpen() { return null; },
  async sessionsHeldSeen() {},
  async sessionsHeldUnread() {},
  async closeIdleChild() { return false; },
  async stopChild() { return true; },
  async onChildStopped() { return () => {}; },
  async sessionsHeldRead() {},
  async onSessionsHeldUnread() { return () => {}; },
  async onSessionsHeldRead() {
    return () => {};
  },
  async onSessionsHeld() {
    return () => {};
  },
  async accountContinueChecks() {
    throw new Error("no core");
  },
  async accountContinue() {
    throw new Error("no core");
  },
  async accountContinueCancel() {},
  async onAccountContinueProgress() {
    return () => {};
  },
  async accountContinueClaim() {
    throw new Error("no core");
  },
  async accountContinueUndo() {
    throw new Error("no core");
  },
  async accountContinueForget() {
    throw new Error("no core");
  },
  async accountMovedHere() {
    return [];
  },
  async accountMoveBack() {
    throw new Error("no core");
  },
  async accountMovedBackTold() {},
  async accountStayHere() {},
  async sessionHold() { throw new Error("no core"); },
  async sessionTakeIn() { throw new Error("no core"); },
  async sessionMoveBack() { throw new Error("no core"); },
  async sessionTakeBack() { throw new Error("no core"); },
  async sessionStartHereAnyway() { throw new Error("no core"); },
  async accountContinueWaiting() {
    return [];
  },
  async accountChoose() {
    throw new Error("no core");
  },
  async accountApprove() {
    throw new Error("no core");
  },
  async accountDecline() {
    throw new Error("no core");
  },
  async accountReopen() {
    throw new Error("no core");
  },
  async accountMetDismiss() {
    throw new Error("no core");
  },
  async accountKeptRemove() {
    throw new Error("no core");
  },
  async accountKeptWriteBack() {
    throw new Error("no core");
  },
  async accountKeyShow() {
    throw new Error("no core");
  },
  async accountKeyFirstShow() {
    throw new Error("no core");
  },
  async accountKeySave() {
    throw new Error("no core");
  },
  async accountKeyCopy() {
    throw new Error("no core");
  },
  async accountKeyCopyEnd() {},
  async onAccountKeySaid() {
    return () => {};
  },
  async accountKeyKept() {
    throw new Error("no core");
  },
  async accountJoinKey() {
    throw new Error("no core");
  },
  async accountPairStart() {
    throw new Error("no core");
  },
  async accountPairCancel() {
    return SIGNED_OUT;
  },
  async accountReset() {
    throw new Error("no core");
  },
  async accountRequestApprove() {
    throw new Error("no core");
  },
  async accountRequestNotMe() {
    throw new Error("no core");
  },
  async accountAnswerDismiss() {
    return SIGNED_OUT;
  },
  async qrCode() {
    return null;
  },
  async accountPhoneStart() {
    throw new Error("no core");
  },
  async accountPhoneCancel() {
    return SIGNED_OUT;
  },
  async accountPhoneAdd() {
    throw new Error("no core");
  },
  async accountPhoneNotMe() {
    throw new Error("no core");
  },
  async accountNewKeyPlan() {
    throw new Error("no core");
  },
  async accountNewKeyMake() {
    throw new Error("no core");
  },
  async onAccountChanged() {
    return () => {};
  },
  async takeOpened() {
    return [];
  },
  async onOpenRequested() {
    return () => {};
  },
  async browserOpen() {
    throw new Error("no core");
  },
  async browserFocus() {
    return { revision: 0, tabs: [], owner: null, active: null };
  },
  async browserCloseOwner() {
    return { revision: 0, tabs: [], owner: null, active: null };
  },
  async browserClose() {
    throw new Error("no core");
  },
  async browserActivate() {
    throw new Error("no core");
  },
  async browserNavigate() {
    throw new Error("no core");
  },
  async browserBack() {
    throw new Error("no core");
  },
  async browserForward() {
    throw new Error("no core");
  },
  async browserReload() {
    throw new Error("no core");
  },
  async browserHome() {
    throw new Error("no core");
  },
  async browserPlace() {},
  async browserHide() {},
  async browserTabs() {
    return { revision: 0, tabs: [], owner: null, active: null };
  },
  async onBrowserTabs() {
    return () => {};
  },
  async browserKeys() {},
  async onBrowserFocused() {
    return () => {};
  },
  async browserSnapshot() {
    throw new Error("no core");
  },
  async browserClick() {
    throw new Error("no core");
  },
  async browserType() {
    throw new Error("no core");
  },
  async browserConsole() {
    return [];
  },
  async browserPresent() { throw new Error("no core"); },
  async browserScreenshot() {
    throw new Error("no core");
  },
  async browserEval() {
    throw new Error("no core");
  },
  async transcripts() {
    return [];
  },
  async transcriptsMany(projects) {
    return projects.map(() => []);
  },
  async sessionTitle() {
    return null;
  },
  async hookStatus(project) {
    return { installed: false, settings: project, events: "" };
  },
  async hookStatusMany(projects) {
    return projects.map((project) => ({
      installed: false,
      settings: project,
      events: "",
    }));
  },
  async hookInstall(project) {
    return { installed: false, settings: project, events: "" };
  },
  async hookUninstall(project) {
    return { installed: false, settings: project, events: "" };
  },
  async gitStatus() {
    return [];
  },
  async gitReviewTargets() {
    return { branch: null, defaultBranch: null, branches: [], commits: [] };
  },
  async gitFiles() {
    return [];
  },
  async gitGrep() {
    return { hits: [], truncated: false };
  },
  async gitDiff() {
    return { lines: [], binary: false, truncated: false };
  },
  async gitRangeStatus() {
    return [];
  },
  async gitRangeDiff() {
    return { lines: [], binary: false, truncated: false };
  },
  async gitContent() {
    return { lines: [], binary: false, truncated: false };
  },
  async gitWatch() {},
  async onGitChanged() {
    return () => {};
  },
  async watchShown() {},
  async onShownChanged() {
    return () => {};
  },
  async fileRead() {
    throw new Error("no core to read the file with");
  },
  async fileWrite() {
    throw new Error("no core to write the file with");
  },
  async pathRename() {
    throw new Error("no core to rename it with");
  },
  async pathDelete() {
    throw new Error("no core to delete it with");
  },
  async revealPath() {},
  async copyText() {},
  async copyImage() {},
  async setUnsaved() {},
  async setRunning() {},
  async onLeaveRequested() {
    return () => {};
  },
  async leaveHeard() {},
  async leaveConfirmed() {},
  async onAppEnding() {
    return () => {};
  },
  async onMenuAction() {
    return () => {};
  },
  async menuKeys() {},
  async menuEnabled() {},
  async menuText() {},
  async createProject() {
    throw new Error("no core to create a project with");
  },
  cloneHome: async () => { throw new Error("Cloning is unavailable"); },
  cloneAvailable: async () => ({ supported: false, version: null }),
  cloneKnown: async () => [],
  cloneParse: async () => { throw new Error("Cloning is unavailable"); },
  cloneCheck: async () => ({ state: "noGit" as const }),
  cloneTrust: async () => { throw new Error("Cloning is unavailable"); },
  cloneTarget: async () => "absent" as const,
  cloneStart: async () => { throw new Error("Cloning is unavailable"); },
  cloneJobs: async () => [],
  cloneCancel: async () => { throw new Error("Cloning is unavailable"); },
  clonePublicKey: async () => null,
  cloneMakeKey: async () => { throw new Error("Cloning is unavailable"); },
  onCloneProgress: async () => () => {},
  async remoteDirs() {
    throw new Error("no core to reach a machine with");
  },
  async machineLists() { return { seq: 0, known: true, machines: [] }; },
  async onMachineListsChanged() { return () => {}; },
  async relayMachines() {
    return { relay: { state: "signed_out" }, machines: [] };
  },
  async relayLook() {},
  async relayOpen() {
    throw new Error("no core to reach a machine with");
  },
  async relayUpdate() {
    throw new Error("no core to reach a machine with");
  },
  async onRelayChanged() {
    return () => {};
  },
  async hostingState() {
    return { open: false, keepAwake: false, heldAwake: false, attached: [] };
  },
  async hostingSet() {
    throw new Error("no core to host with");
  },
  async hostingKeepAwake() {},
  async hostingDisconnect() {},
  async onHostingChanged() {
    return () => {};
  },
  async remoteDisconnect() {},
  async remoteRetry() {},
  async remoteStopChecked() {
    return null;
  },
  async remoteStopSessions() {},
  async remoteRestart() {},
  async remoteRetire() {
    return false;
  },
  async remoteDaemons() {
    return [];
  },
  async onRemoteDaemon() {
    return () => {};
  },
  async remoteStates() {
    return [];
  },
  async onRemoteState() {
    return () => {};
  },
  async onIdleStopped() {
    return () => {};
  },
  async onPtyTruncated() {
    return () => {};
  },
  async remoteRunning() {
    return [];
  },
  async remoteClient() {
    return { client: "", label: "" };
  },
  async onPhoneProject() {
    return () => {};
  },
  async onStarted() {
    return () => {};
  },
  async onClients() {
    return () => {};
  },
};

declare global {
  interface Window {
    __TAURI_INTERNALS__?: unknown;
    /** Set by the end-to-end tests before the app loads. */
    __CHORD_CORE__?: Core;
  }
}

export function core(): Core {
  if (typeof window === "undefined") return detachedCore;
  if (window.__CHORD_CORE__) return window.__CHORD_CORE__;
  if (window.__TAURI_INTERNALS__) return tauriCore;
  return detachedCore;
}
