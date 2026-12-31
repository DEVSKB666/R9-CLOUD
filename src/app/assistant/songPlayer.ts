/** One song preview plays at a time, in the app's song player, and every button that can play it shows the same state. */
import { useSyncExternalStore } from "react";
import { call } from "../../lib/api";

interface Player {
  /** The song in the player: "song:123". */
  song: string | null;
  status: "idle" | "loading" | "playing";
  /** 0-1. */
  progress: number;
}
const IDLE: Player = { song: null, status: "idle", progress: 0 };
let player = IDLE;
let turn = 0;
const listeners = new Set<() => void>();
function set(next: Player) {
  player = next;
  listeners.forEach((listener) => listener());
}

export const useSongPlayer = () =>
  useSyncExternalStore(
    (listener) => {
      listeners.add(listener);
      return () => listeners.delete(listener);
    },
    () => player,
  );

async function follow(song: string, mine: number) {
  for (;;) {
    const s = await call<{ playing: boolean; position: number; duration: number } | null>("stem_player_status").catch(() => null);
    if (mine !== turn) return;
    if (!s?.playing) return set(IDLE);
    set({ song, status: "playing", progress: s.duration ? s.position / s.duration : 0 });
    await new Promise((done) => setTimeout(done, 120));
  }
}

export async function playSong(song: string) {
  const mine = ++turn;
  set({ song, status: "loading", progress: 0 });
  try {
    await call("music_play_preview", { song });
    if (mine !== turn) return;
    await call("stem_player_control", { action: "play", value: null });
    if (mine === turn) void follow(song, mine);
  } catch (e) {
    if (mine === turn) set(IDLE);
    throw e;
  }
}

export async function stopSong() {
  turn++;
  set(IDLE);
  await call("stem_player_control", { action: "pause", value: null }).catch(() => {});
}
