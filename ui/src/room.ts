// Комната для игры с друзьями в одной сети. Живёт в ядре (одна на лаунчер), здесь — её состояние
// для интерфейса: переживает переходы между экранами.
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { useEffect, useState } from "react";
import type { Instance, LoaderKind } from "./api";

export type CopyGroup = "config" | "servers" | "scripts";
/** Сборка хозяина комнаты, коротко. */
export type BuildOffer = {
  name: string; game_version: string; loader: LoaderKind; loader_version: string | null;
  mods: number; resourcepacks: number; shaders: number; size: number;
  groups: { group: CopyGroup; files: number; size: number }[];
};
export type BuildChanges = { added: number; removed: number; order: boolean };
export type Diagnosis = { lan: string[]; vpn: string[]; port: boolean; catalog: boolean; relay: boolean; windows: boolean };
export type Copied = { instance: Instance; missing: string[]; blocked: string[] };

type CoreEvent =
  | { kind: "waiting" }
  | { kind: "world_open"; motd: string; port: number }
  | { kind: "guest_found"; ip: string }
  | { kind: "internet"; ok: boolean }
  | { kind: "searching" }
  | { kind: "joined"; motd: string; host: string; port: number; internet: boolean }
  | { kind: "lost"; reason: string }
  | { kind: "error"; message: string };

export type RoomState =
  | { role: "none"; error?: string }
  | { role: "host"; code: string; world?: string; guests: number; internet?: boolean }
  | { role: "guest"; code: string; world?: string; internet?: boolean; lost?: boolean };

let state: RoomState = { role: "none" };
const subs = new Set<(s: RoomState) => void>();
const set = (s: RoomState) => { state = s; subs.forEach((f) => f(s)); };
const seen = new Set<string>();
// Сборка, которую хозяин даёт скопировать: нужна и при смене кода.
let hostInstance: string | undefined;

listen<CoreEvent>("room-event", ({ payload: e }) => {
  if (e.kind === "error") set({ role: "none", error: e.message });
  else if (state.role === "host" && e.kind === "world_open") set({ ...state, world: e.motd });
  else if (state.role === "host" && e.kind === "internet") set({ ...state, internet: e.ok });
  else if (state.role === "host" && e.kind === "guest_found" && !seen.has(e.ip)) { seen.add(e.ip); set({ ...state, guests: seen.size }); }
  else if (state.role === "guest" && e.kind === "joined") set({ ...state, world: e.motd, internet: e.internet, lost: false });
  else if (state.role === "guest" && e.kind === "lost") set({ ...state, world: undefined, lost: true });
}).catch(() => {});

export const room = {
  create: async (instance?: string) => { seen.clear(); hostInstance = instance; set({ role: "host", code: await invoke<string>("room_create", { instance }), guests: 0 }); },
  join: async (code: string) => set({ role: "guest", code: await invoke<string>("room_join", { code }) }),
  newCode: async () => { seen.clear(); set({ role: "host", code: await invoke<string>("room_new_code", { instance: hostInstance }), guests: 0 }); },
  lastCode: () => invoke<string | null>("room_last_code"),
  offer: (code: string) => invoke<BuildOffer>("room_offer", { code }),
  copy: (code: string, groups: CopyGroup[]) => invoke<Copied>("room_copy", { code, groups }),
  changes: (code: string, instance: string) => invoke<BuildChanges | null>("room_changes", { code, instance }),
  update: (code: string, instance: string) => invoke<Copied>("room_update", { code, instance }),
  diagnose: () => invoke<Diagnosis>("room_diagnose"),
  leave: async () => { await invoke("room_leave"); set({ role: "none" }); },
};

/** Код для глаз: K7M2-QX4W-BN8T. */
export const prettyCode = (c: string) => c.replace(/-/g, "").replace(/(.{4})(?=.)/g, "$1-");

export function useRoom(): RoomState {
  const [s, setS] = useState(state);
  useEffect(() => { subs.add(setS); return () => { subs.delete(setS); }; }, []);
  return s;
}
