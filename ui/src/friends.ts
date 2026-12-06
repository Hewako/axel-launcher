// Друзья (1.1.1): UID, заявки, статусы и приглашения в комнату. Узел друзей живёт в ядре,
// здесь — его состояние для интерфейса: переживает переходы между экранами.
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { useEffect, useState } from "react";
import { pushNote, systemNotify } from "./notify";
import { t } from "./i18n";

export type Person = { key: string; uid: string; nick: string; at: number };
export type Book = { friends: Person[]; incoming: Person[]; outgoing: Person[]; recent: Person[] };
export type FriendStatus = { key: string; online: boolean; playing: string | null; server: string | null; known_server: string | null };
export type Invite = { person: Person; code: string; at: number };

type CoreEvent =
  | { kind: "request"; person: Person }
  | { kind: "accepted"; person: Person }
  | { kind: "removed"; key: string }
  | { kind: "invite"; person: Person; code: string };

type State = { uid: string | null; book: Book; statuses: Record<string, FriendStatus>; invites: Invite[] };
const empty: Book = { friends: [], incoming: [], outgoing: [], recent: [] };
let state: State = { uid: null, book: empty, statuses: {}, invites: [] };
const subs = new Set<(s: State) => void>();
const set = (s: Partial<State>) => { state = { ...state, ...s }; subs.forEach((f) => f(state)); };

/** UID по группам: K7M2QX4WBN8TR3D → K7M2Q-X4WBN-8TR3D. */
export const prettyUid = (uid: string) => uid.replace(/-/g, "").replace(/(.{5})(?=.)/g, "$1-");

const reload = async () => {
  try {
    const info = await invoke<{ uid: string | null; book: Book }>("friends_info");
    set({ uid: info.uid, book: info.book });
  } catch { /* узел ещё не поднялся */ }
};

listen<CoreEvent>("friend-event", ({ payload: e }) => {
  reload();
  if (e.kind === "request") {
    const title = t("{0} хочет добавить вас в друзья", e.person.nick);
    pushNote({ kind: "info", title, body: t("Принять заявку можно на вкладке «Друзья».") });
    systemNotify(title);
  } else if (e.kind === "accepted") {
    pushNote({ kind: "info", title: t("{0} теперь у вас в друзьях", e.person.nick) });
  } else if (e.kind === "invite") {
    set({ invites: [{ person: e.person, code: e.code, at: Date.now() }, ...state.invites.filter((i) => i.person.key !== e.person.key)] });
    const title = t("{0} зовёт вас в комнату", e.person.nick);
    pushNote({ kind: "info", title, body: t("Войти можно на вкладке «Друзья».") });
    systemNotify(title);
  }
}).catch(() => {});

/** Опрос друзей раз в минуту: кто в сети и где играет; новый сервер из вашего списка — уведомление. */
export function startFriendsPolling() {
  const tick = async () => {
    await reload();
    if (!state.uid || state.book.friends.length === 0) return;
    try {
      const list = await invoke<FriendStatus[]>("friends_statuses");
      const next: Record<string, FriendStatus> = {};
      for (const s of list) {
        next[s.key] = s;
        const was = state.statuses[s.key];
        if (s.known_server && s.known_server !== was?.known_server) {
          const nick = state.book.friends.find((p) => p.key === s.key)?.nick ?? "";
          const title = t("{0} зашёл на сервер «{1}»", nick, s.known_server);
          pushNote({ kind: "info", title });
          systemNotify(title);
        }
      }
      set({ statuses: next });
    } catch { /* без интернета — в следующий раз */ }
  };
  // Первый раз — когда узел успеет подняться.
  const first = setTimeout(tick, 5_000);
  const timer = setInterval(tick, 60_000);
  return () => { clearTimeout(first); clearInterval(timer); };
}

export const friends = {
  reload,
  add: async (uid: string) => { const p = await invoke<Person>("friends_add", { uid }); await reload(); return p; },
  accept: async (key: string) => { await invoke("friends_accept", { key }); await reload(); },
  decline: async (key: string) => { await invoke("friends_decline", { key }); await reload(); },
  remove: async (key: string) => { await invoke("friends_remove", { key }); await reload(); },
  invite: (key: string, code: string) => invoke("friends_invite", { key, code }),
  dropInvite: (key: string) => set({ invites: state.invites.filter((i) => i.person.key !== key) }),
};

export function useFriends(): State {
  const [s, setS] = useState(state);
  useEffect(() => { subs.add(setS); setS(state); reload(); return () => { subs.delete(setS); }; }, []);
  return s;
}
