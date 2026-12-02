import { invoke } from "@tauri-apps/api/core";
import type {
  AppInfo,
  ApiProbe,
  Config,
  ModelCandidate,
  ModelInfo,
  PathInfo,
  ServerStatus,
  Session,
  SessionSummary,
  Skill,
  WorkspaceTreeEntry,
} from "./types";

export const api = {
  getConfig: () => invoke<Config>("get_config"),
  saveConfig: (config: Config) => invoke<Config>("save_config", { config }),
  getAppInfo: () => invoke<AppInfo>("get_app_info"),
  listModels: () => invoke<ModelCandidate[]>("list_models"),
  modelInfo: (path: string) => invoke<ModelInfo>("model_info", { path }),
  localPathInfo: (path: string) => invoke<PathInfo>("local_path_info", { path }),
  openLocalPath: (path: string, force = false) =>
    invoke<void>("open_local_path", { path, force }),
  readPreview: (path: string) => invoke<string>("read_preview", { path }),
  undoLast: () => invoke<string>("undo_last"),
  workspaceTree: (path?: string, depth = 2) =>
    invoke<WorkspaceTreeEntry[]>("workspace_tree", { path, depth }),
  testApiConnection: (baseUrl: string, apiKey: string) =>
    invoke<ApiProbe>("test_api_connection", { baseUrl, apiKey }),
  listSkills: () => invoke<Skill[]>("list_skills"),
  saveSkill: (skill: Skill) => invoke<Skill>("save_skill", { skill }),
  deleteSkill: (id: string) => invoke<void>("delete_skill", { id }),
  importModel: (path: string) => invoke<Config>("import_model", { path }),

  serverStatus: () => invoke<ServerStatus>("server_status"),
  serverLogs: (limit = 200) => invoke<string>("server_logs", { limit }),
  serverStart: () => invoke<ServerStatus>("server_start"),
  serverStop: () => invoke<ServerStatus>("server_stop"),
  serverRestart: () => invoke<ServerStatus>("server_restart"),

  listSessions: () => invoke<SessionSummary[]>("list_sessions"),
  createSession: () => invoke<Session>("create_session"),
  getSession: (id: string) => invoke<Session>("get_session", { id }),
  deleteSession: (id: string) => invoke<void>("delete_session", { id }),
  renameSession: (id: string, title: string) =>
    invoke<Session>("rename_session", { id, title }),

  sendMessage: (sessionId: string, content: string) =>
    invoke<void>("send_message", { sessionId, content }),
  cancelRun: (sessionId: string) => invoke<void>("cancel_run", { sessionId }),
  resolveApproval: (callId: string, allow: boolean) =>
    invoke<void>("resolve_approval", { callId, allow }),

  getAuditTail: (limit = 100) => invoke<string>("get_audit_tail", { limit }),
  exportSession: (id: string) => invoke<string>("export_session", { id }),
};

export function errorMessage(error: unknown): string {
  if (typeof error === "string") return error;
  if (error instanceof Error) return error.message;
  if (error && typeof error === "object" && "message" in error) {
    return String((error as { message: unknown }).message);
  }
  return String(error);
}
