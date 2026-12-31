import { extractSoundWords } from "../lib/search/soundTypes";
// Development-only visual fixtures. Never imported on native Tauri or production builds.
import type { Playback, Query, Sample, Settings } from "../lib/types";
const packs = [
  ["night", "Midnight Circuit", "rose", "Techno"],
  ["velvet", "Velvet Hours", "amber", "House"],
  ["ron", "RONGLAAB — ชุดเสียงสำหรับเพลงถัดไป", "blue", "Electronic"],
  ["analog", "Analog Studies", "mint", "House"],
  ["dust", "Dust & Rhythm", "sand", "Hip Hop"],
  ["bloom", "After Hours", "violet", "Ambient"],
  ["vocal", "Vocal Fragments", "cyan", "Pop"],
  ["glass", "Glass Memories", "rose", "Electronic"],
].map(([id, name, color, genre]) => ({ id, name, color, genre, coverAssetId: ["night", "ron", "dust", "glass"].includes(id) ? `cover-${id}` : null, count: 24, folders: ["Drums/Kicks", "Drums/Percussion", "Melodic/Bass", "Melodic/Synths", "Melodic/Keys", "Textures"] }));
const instruments = ["Drums", "Bass", "Synth", "Keys", "Percussion", "FX"];
const folderOf = ["Drums/Kicks", "Melodic/Bass", "Melodic/Synths", "Melodic/Keys", "Drums/Percussion", "Textures"];
const names = [
  "Funky night kick",
  "Warm analog bass",
  "Glass arpeggio",
  "คอร์ดเปียโนยามค่ำคืน",
  "Loose shaker groove",
  "Afterglow texture",
];
const sounds: Sample[] = Array.from({ length: Math.max(1,Math.min(5000,Number(new URLSearchParams(location.search).get("benchRows"))||192)) }, (_, i) => {
  const p = packs[Math.floor(i / 24)%packs.length];
  return {
    id: i.toString(16).padStart(64, "0"),
    name: `${names[i % 6]} ${String(i + 1).padStart(2, "0")}`,
    filename: `sample_${i}_136_Cmin.wav`,
    pack: p.name,
    packId: p.id,
    folderPath: folderOf[i % 6],
    instrument: instruments[i % 6],
    genre: p.genre,
    kind: i % 4 ? "Loop" : "One-shot",
    bpm: 112 + (i % 5) * 6,
    key: ["C minor", "F minor", "D major", "A minor"][i % 4],
    duration: i % 4 ? 7.05 : 0.7,
    sampleRate: 48000,
    channels: 2,
    bytes: 1353600,
    tags: [instruments[i % 6].toLowerCase(), "warm", "analog"],
    waveform: Array.from(
      { length: 160 },
      (_, n) =>
        0.12 +
        Math.abs(Math.sin(n * (0.17 + (i % 7) * 0.02)) * Math.cos(n * 0.13)) *
          0.82,
    ),
    features: [],
    favorite: i % 7 === 0,
    source: "cloud",
    localAvailable: i % 3 === 0,
    ready: i % 3 === 0,
    color: p.color,
    coverAssetId: p.coverAssetId,
    cloudState: i % 3 === 0 ? "downloaded" : "online",
    createdAt: 1700000000000 + i,
  };
});
// The list draws cloud sounds from their server waveform: min/max pairs as signed bytes.
for (const s of sounds)
  s.waveformV3 = {
    peaks: btoa(String.fromCharCode(...s.waveform.flatMap((v) => {
      const byte = Math.round(Math.sqrt(v) * 127);
      return [256 - byte, byte];
    }))),
    frames: Math.round(s.duration * 100), rate: 100, lanes: 1, version: "preview",
  };
let settings: Settings = {
  reduceMotion: false,
  reduceTransparency: false,
  language: "th",
  theme: "dark",
  density: "comfortable",
  sampleView: (new URLSearchParams(location.search).get("view") as Settings["sampleView"]) ?? "list",
  textScale: 100,
  autoplay: false,
  keyboardShortcuts: true,
  showDemoSounds: true,
  apiUrl: "http://127.0.0.1:8787",
  supabaseUrl: "",
  supabaseAnonKey: "",
  driveClientId: "",
  driveClientSecret: "",
  cacheLimitGb: 4,
  minFreeGb: 10,
  autoPrepare: false,
  analysisPaused: false,
};
let playback: Playback = {
  playing: false,
  looping: false,
  position: 0,
  duration: 0,
  volume: 0.75,
  sampleId: "",
  error: null,
};
let last = performance.now();
const readonly = () => {
  throw new Error(
    "UI preview is read-only. Open the native app to use files or manage the workspace.",
  );
};
/** Close enough for the preview: tempo only, as crates/library/src/project_match.rs does it. */
const fits = (s: Sample, q: Query) =>
  q.matchBpm == null || q.kind === "One-shot" ||
  (q.matchHalfDouble ? [1, 0.5, 2] : [1]).some((speed) => Math.abs((s.bpm ?? 0) / speed - q.matchBpm!) <= (q.matchRange ?? 5));
/** UI preview only: a song as Deezer describes one, with an abstract cover (no real artwork). */
/** The assistant's saved conversations, for as long as the page is open. */
type PreviewChat = { id: string; title: string; updated: number; turns: unknown[] };
const previewChats = new Map<string, PreviewChat>();
const PREVIEW_SONG = {
  ref: "song:1", id: 1, title: "Blinding Lights", artist: "The Weeknd", album: "After Hours", seconds: 200, bpm: 171, released: "2019-11-29",
  preview: "https://cdnt-preview.dzcdn.net/preview.mp3", link: "https://www.deezer.com/track/1",
  cover: "data:image/svg+xml;utf8," + encodeURIComponent(`<svg xmlns="http://www.w3.org/2000/svg" width="400" height="400"><defs><linearGradient id="g" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="#ff3d6e"/><stop offset="1" stop-color="#3a0d4f"/></linearGradient></defs><rect width="400" height="400" fill="url(#g)"/><circle cx="270" cy="150" r="90" fill="#ffb23f" opacity=".85"/></svg>`),
};

/** UI preview only: the model's two steps (ask for skills, then answer), so every card can be seen. */
function previewSkills(asked: string, rounds: { calls: { name: string }[]; results: { refs?: string[] }[] }[]) {
  const refs = rounds.flatMap((r) => r.results.flatMap((x) => x.refs ?? []));
  const first = (prefix: string) => refs.find((r) => r.startsWith(prefix));
  const want = (name: string, args: Record<string, unknown>) => ({ name, args, effect: "read" });
  if (!rounds.length) {
    if (/รูป|ปกเพลง|picture|cover art/i.test(asked)) return { say: "กดปุ่มด้านล่างเพื่อเริ่มสร้างปกเพลงได้เลย", blocks: [{ type: "action", label: "สร้างปกเพลง", call: { name: "make_image", args: { prompt: "ทะเลสงบยามเย็น พระอาทิตย์ดวงใหญ่แตะขอบฟ้า สไตล์เรโทรยุค 80 ไม่มีตัวหนังสือ", size: "1024x1024" }, effect: "confirm" } }], followUps: ["ขอแบบกลางคืนมีพระจันทร์"], checked: "ok" };
    if (/ทำไม|ใหม่|ใคร|why|new in|who is/i.test(asked)) return { skills: [want("web_search", { query: "ทำไมท้องฟ้าตอนพระอาทิตย์ตกเป็นสีส้ม", more: ["why is the sky orange at sunset rayleigh scattering"], read: 2 })] };
    if (/\d\s*[-+*/×÷]\s*\d|hz|ไร่/i.test(asked)) return { skills: [want("calculate", { expression: "60000 / 128 / 2" }), want("convert_units", { value: 2.5, from: "ไร่", to: "ตารางเมตร" }), want("note_info", { hz: 50 })] };
    if (/bpm|คีย์|key/i.test(asked) && /blinding|เพลง|song/i.test(asked)) return { skills: [want("find_song", { query: "Blinding Lights" })] };
    if (/mix|เข้ากับ|camelot/i.test(asked)) return { skills: [want("key_info", { key: "A minor" })] };
    if (/คอร์ด|chord/i.test(asked)) return { skills: [want("make_chords", { key: "D minor", style: "Lo-fi / Jazz" })] };
    if (/delay|ms/i.test(asked)) return { skills: [want("tempo_math", { bpm: 128 })] };
    if (/kit|ชุด/i.test(asked)) return { skills: [want("build_kit", { genre: "Trap", bpm: 140, key: "F minor" })] };
    if (/file:\d/.test(asked)) return { skills: [want("analyze_file", { file: asked.match(/file:\d+/)![0] })] };
    if (/คล้าย|like|sounds like/i.test(asked)) return { skills: [want("artist_info", { query: "The Weeknd" })] };
    if (/stems|ยังไง|how/i.test(asked)) return { skills: [want("app_help", { topic: "stems" })] };
    return { skills: [want("search_sounds", { title: "กลองจังหวะแน่น", instruments: ["Drums"] })] };
  }
  if (rounds.length === 1 && first("songs:")) return { skills: [want("song_details", { song: "song:1" }), want("song_key", { song: "song:1" })] };
  if (rounds.length === 1 && first("artist:")) return { skills: [want("similar_artists", { artist: "artist:1" })] };
  const block = (type: string, prefix: string) => (first(prefix) ? [{ type, ref: first(prefix) }] : []);
  if (first("web:")) return { say: "เพราะตอนพระอาทิตย์ตก แสงต้องเดินทางผ่านชั้นบรรยากาศหนากว่าตอนกลางวันมาก\n- แสงสีน้ำเงินถูกโมเลกุลอากาศกระเจิงออกไปเกือบหมดระหว่างทาง (การกระเจิงแบบเรย์ลี)\n- แสงสีส้มและแดงกระเจิงน้อยกว่า จึงมาถึงตาเรามากกว่า\nถ้ามีฝุ่นหรือเมฆบางๆ สีจะยิ่งเข้มขึ้น", blocks: [{ type: "sources", refs: refs.filter((r) => r.startsWith("page:")) }], followUps: ["ทำไมตอนเที่ยงท้องฟ้าถึงเป็นสีฟ้า", "ดาวดวงอื่นเห็นท้องฟ้าสีอะไร"], checked: "ok", verified: { ok: true, problem: null } };
  if (first("calc:")) return { say: "ได้ผลตามนี้", blocks: refs.filter((r) => /^(calc|note):/.test(r)).map((ref) => ({ type: ref.split(":")[0], ref })), followUps: [], checked: "ok" };
  if (first("songkey:")) return { say: "Blinding Lights ของ The Weeknd อยู่คีย์ F minor ที่ 171 BPM แหล่งที่คนเขียนกับการวัดเสียงตรงกัน ส่วนเว็บฐานข้อมูลที่ลอกผลวิเคราะห์อัตโนมัติมาบอกเป็น Db major", blocks: [...block("songkey", "songkey:"), { type: "sources", refs: refs.filter((r) => r.startsWith("page:")) }], followUps: ["คีย์ไหนมิกซ์เข้ากับ F minor", "โหลดเพลงนี้ให้หน่อย"], checked: "ok", verified: { ok: true, problem: null } };
  if (first("key:")) return { say: "A minor อยู่ที่ 8A บนวงล้อ Camelot มิกซ์เข้ากับ 7A, 9A และ 8B", blocks: block("key", "key:"), followUps: ["ทำคอร์ดใน A minor ให้หน่อย"], checked: "ok" };
  if (first("chords:")) return { say: "นี่คือคอร์ด lo-fi สี่ห้องใน D minor จากระบบคอร์ดของแอป กดฟังหรือส่งเข้า FL ได้", blocks: [...block("progression", "chords:"), { type: "action", label: "ใส่ลง FL", call: { name: "send_chords_to_fl", args: { chords: first("chords:"), withBass: true }, effect: "confirm" } }], followUps: [], checked: "ok" };
  if (first("tempo:")) return { say: "ที่ 128 BPM โน้ต 1/8 ยาว 234.38 ms", blocks: block("tempo", "tempo:"), followUps: [], checked: "ok" };
  if (first("kit:")) {
    const sounds = refs.filter((r) => r.startsWith("sound:")).slice(0, 6);
    return { say: "จัดชุดเสียง trap 140 BPM จากคลังของคุณให้แล้ว", blocks: [...block("kit", "kit:"), { type: "action", label: "เพิ่มทั้งชุดในรายการโปรด", call: { name: "favorite", args: { sounds }, effect: "confirm" } }], followUps: ["หา 808 ที่หนักกว่านี้"], checked: "ok" };
  }
  if (first("analysis:")) return { say: "ไฟล์ของคุณอยู่ที่ 124 BPM คีย์ A minor ความดัง -9.2 LUFS", blocks: block("analysis", "analysis:"), followUps: ["หาเสียงที่เข้ากับไฟล์นี้"], checked: "ok" };
  if (first("artists:")) return { say: "ศิลปินที่ Deezer จัดว่าใกล้กับ The Weeknd มีตามนี้", blocks: [{ type: "artist", ref: "artist:1" }, ...block("artists", "artists:")], followUps: [], checked: "ok" };
  if (first("help:")) return { say: "ทำตามนี้ได้เลย", blocks: block("help", "help:"), followUps: [], checked: "ok" };
  return { say: "เริ่มจากกลองชุดนี้ก่อน", blocks: block("sounds", "search:"), followUps: [], checked: "ok" };
}

export async function previewCall(
  command: string,
  args: Record<string, unknown>,
): Promise<unknown> {
  const params = new URLSearchParams(location.search);
  const fixture = params.get("state");
  if (command === "get_settings") return { ...settings };
  if (command === "cover_preview") {
    const hue = [...String(args.id)].reduce((h, c) => (h * 31 + c.charCodeAt(0)) % 360, 7);
    return `data:image/svg+xml,${encodeURIComponent(`<svg xmlns="http://www.w3.org/2000/svg" width="300" height="300"><defs><linearGradient id="g" x2="1" y2="1"><stop stop-color="hsl(${hue} 70% 58%)"/><stop offset="1" stop-color="hsl(${(hue + 70) % 360} 60% 22%)"/></linearGradient></defs><rect width="300" height="300" fill="url(#g)"/><circle cx="190" cy="120" r="78" fill="hsl(${(hue + 180) % 360} 80% 74%)"/><path d="M0 210 90 150 170 215 230 175 300 230V300H0Z" fill="#0008"/></svg>`)}`;
  }
  if (command === "save_settings") {
    settings = { ...(args.settings as Settings) };
    return null;
  }
  if (command === "preset_search") {
    const q = args.query as Record<string, unknown>;
    const items = Array.from({ length: 8 }, (_, i) => ({
      id: (i + 500).toString(16).padStart(64, "0"),
      name: [
        "Warm Master Chain",
        "Vocal Space",
        "Parallel Drum Bus",
        "Late Night Glue",
      ][i % 4],
      filename: `chain_${i}.fst`,
      pack: packs[i % packs.length].name,
      packId: packs[i % packs.length].id,
      tags: ["mixer", "master"],
      ready: i % 2 === 0,
      coverAssetId: null,
      assetKind: "preset",
      daw: "fl-studio",
      presetType: "mixer",
      savedWithFlVersion: "21.2.2.3914",
      inspectionStatus: i % 3 ? "complete" : "partial",
      pluginChain: [
        {
          slot: 0,
          name: "Pro-Q 3",
          internalName: "Fruity Wrapper",
          pluginKind: "external",
        },
        {
          slot: 1,
          name: "Fruity Parametric EQ 2",
          internalName: "Fruity Parametric EQ 2",
          pluginKind: "built-in",
        },
        {
          slot: 3,
          name: "Pro-Q 3",
          internalName: "Fruity Wrapper",
          pluginKind: "external",
        },
      ],
      emptySlots: [2],
      requiredPlugins: ["Pro-Q 3"],
      cloudState: "available",
      size: 16399,
      version: "1",
    })).filter(
      (p) =>
        (!q.text ||
          `${p.name} ${p.pack}`
            .toLowerCase()
            .includes(String(q.text).toLowerCase())) &&
        (!q.presetType || p.presetType === q.presetType),
    );
    return {
      items: items.slice(Number(q.offset ?? 0), Number(q.offset ?? 0) + 100),
      total: items.length,
    };
  }
  if (command === "samples_by_ids") {
    const ids = (args.ids as string[]) ?? [];
    return ids.map((id) => sounds.find((s) => s.id === id)).filter(Boolean);
  }
  if (command === "project_match_open")
    return params.get("fl") === "off"
      ? { status: "closed", project: null, live: false, restart: false }
      : { status: "open", live: true, restart: false, project: { name: "PROJECT 136", bpm: 124, key: "A minor", modified: Date.now() } };
  if (command === "project_match_recent")
    return [["PROJECT 136 X EDIT vocal chop final master v2", 136, "F minor"], ["PROJECT 136 X EDIT vocal chop final master v3", 136, "C major"], ["Bangkok House", 126, "D minor"]].map(([name, bpm, key], i) => ({ name, bpm, key, modified: Date.now() - i * 9e7 }));
  if (command === "project_match_pick") return { name: "SKB ID", bpm: 118, key: "E minor", modified: Date.now() };
  if (command === "matching_packs")
    return packs.map((p) => ({ id: p.id, count: sounds.filter((s) => s.packId === p.id && fits(s, args.query as Query)).length })).filter((p) => p.count).sort((a, b) => b.count - a.count);
  if (command === "library_search") {
    if (fixture === "loading") return new Promise(() => {});
    if (fixture === "error")
      throw new Error("The preview library is temporarily unavailable.");
    const q = args.query as Record<string, unknown>;
    const filtered =
      fixture === "empty"
        ? []
        : sounds.filter(
            (s) =>
              (!q.text ||
                `${s.name} ${s.pack} ${s.tags.join(" ")}`
                  .toLowerCase()
                  .includes(String(q.text).toLowerCase())) &&
              (!q.pack || s.packId === q.pack) &&
              (!q.favorites || s.favorite) &&
              (!q.folderPath || `${s.folderPath}/`.startsWith(`${q.folderPath}/`)) &&
              (!q.categoryId ||
                s.categoryIds?.includes(String(q.categoryId))) &&
              (!q.instrument || q.instrument === s.instrument) &&
              ((q.types as string[] | undefined) ?? []).every((x) => extractSoundWords(s.name).types.includes(x)) &&
              !((q.excludeTypes as string[] | undefined) ?? []).some((x) => extractSoundWords(s.name).types.includes(x)) &&
              (!q.genre || q.genre === s.genre) &&
              (!q.kind || q.kind === s.kind) &&
              (!q.downloaded || s.ready) &&
              (!q.tag || s.tags.includes(String(q.tag))) &&
              (!q.keyRoot || s.key?.startsWith(String(q.keyRoot) + " ")) &&
              (!q.keyMode || s.key?.endsWith(" " + String(q.keyMode))) &&
              (!q.key || q.key === s.key) &&
              (!q.bpmMin || s.bpm! >= Number(q.bpmMin)) &&
              (!q.bpmMax || s.bpm! <= Number(q.bpmMax)) &&
              fits(s, q as unknown as Query),
          );
    const sorted = [...filtered].sort((a, b) =>
      q.sort === "name"
        ? a.name.localeCompare(b.name)
        : q.sort === "bpm"
          ? a.bpm! - b.bpm!
          : q.sort === "match" && q.matchBpm
            ? Math.abs(a.bpm! - Number(q.matchBpm)) - Math.abs(b.bpm! - Number(q.matchBpm))
          : q.sort === "duration"
            ? a.duration - b.duration
            : b.createdAt - a.createdAt,
    );
    return {
      total: sorted.length,
      samples: sorted.slice(Number(q.offset ?? 0), Number(q.offset ?? 0) + Math.min(500, Number(q.limit ?? 100))),
    };
  }
  if (command === "library_stats")
    return {
      samples: sounds.length,
      favorites: sounds.filter((s) => s.favorite).length,
      packs: packs.length,
      totalBytes: 285_000_000,
      vaultBytes: 92_000_000,
      cacheBytes: 4_000_000,
      freeBytes: 350_000_000_000,
      vaultPath: "~/Music/R9 CLOUD/Library",
      demoSamples: 0,
    };
  if (command === "warm_preview") return null;
  if (command === "library_facets") {
    // UI preview: classify the fixture sounds with the same vocabulary as the app
    // and count over the current filters (each facet leaves its own filter out).
    const q = ((args as { query?: Query }).query ?? {}) as Partial<Query>;
    const rows = sounds.map((s) => ({ s, types: extractSoundWords(s.name).types }));
    const pass = (r: (typeof rows)[number], skip: "instrument" | "genre" | "types" | "") =>
      (skip === "instrument" || !q.instrument || r.s.instrument === q.instrument) &&
      (skip === "genre" || !q.genre || r.s.genre === q.genre) &&
      (skip === "types" || ((q.types ?? []).every((t) => r.types.includes(t)) && !(q.excludeTypes ?? []).some((t) => r.types.includes(t))));
    const count = (values: string[]) => Object.entries(values.reduce<Record<string, number>>((m, v) => ({ ...m, [v]: (m[v] ?? 0) + 1 }), {}))
      .map(([value, n]) => ({ value, count: n })).sort((a, b) => b.count - a.count);
    const byParent = rows.filter((r) => pass(r, "instrument") && (q.genre ? r.s.genre === q.genre : true));
    const instruments = count(byParent.map((r) => r.s.instrument)).map((i) => ({
      ...i, types: count(byParent.filter((r) => r.s.instrument === i.value).flatMap((r) => r.types)),
    }));
    const chipRows = rows.filter((r) => pass(r, "types") && !(q.excludeTypes ?? []).some((t) => r.types.includes(t)));
    const active = [...(q.types ?? []).map((v) => [v, "include"]), ...(q.excludeTypes ?? []).map((v) => [v, "exclude"])] as [string, string][];
    const chips = [
      ...active.map(([value, state]) => ({ value, count: chipRows.filter((r) => r.types.includes(value)).length, state })),
      ...count(chipRows.flatMap((r) => r.types)).filter((c) => !active.some(([v]) => v === c.value) && c.count < chipRows.length).map((c) => ({ ...c, state: "" })),
    ].slice(0, 12);
    return {
      instruments: [...new Set(sounds.map((s) => s.instrument))],
      genres: [...new Set(sounds.map((s) => s.genre))],
      tags: [],
      smart: { total: chipRows.length, instruments, genres: count(rows.filter((r) => pass(r, "genre")).map((r) => r.s.genre)), chips },
    };
  }
  if (command === "list_packs") return packs;
  if (command === "get_session")
    return {
      authenticated: params.get("account") !== "guest",
      isOwner: !["guest", "customer"].includes(params.get("account") ?? ""),
      role:
        params.get("account") === "guest"
          ? "guest"
          : params.get("account") === "customer"
            ? "customer"
            : "owner",
      accessStatus: "active",
      credits: 0,
      email: "studio@example.com",
      userId: "00000000-0000-4000-8000-000000000001",
    };
  if (command === "notifications")
    return [
      {
        id: "1",
        title: "New sounds",
        body: "8 sounds added to your library",
        createdAt: Date.now() - 60000,
        read: true,
      },
      {
        id: "2",
        title: "Library connected",
        body: "Midnight Circuit",
        createdAt: Date.now() - 3600000,
        read: true,
      },
    ];
  if (command === "toggle_favorite") {
    const s = sounds.find((s) => s.id === args.id);
    if (s) {
      s.favorite = !s.favorite;
      return s.favorite;
    }
    return false;
  }
  if (command === "play_sample" || command === "listen_full") {
    const s = sounds.find((s) => s.id === args.id);
    if (s)
      playback = {
        ...playback,
        sampleId: s.id,
        duration: s.duration,
        position: 0,
        playing: true,
      };
    last = performance.now();
    return {};
  }
  if (command === "playback_status") {
    const now = performance.now();
    if (playback.playing) {
      playback.position += (now - last) / 1000;
      if (playback.position >= playback.duration) {
        playback.position = playback.looping ? 0 : playback.duration;
        playback.playing = playback.looping;
      }
    }
    last = now;
    return { ...playback };
  }
  if (command === "playback_control") {
    if (args.action === "toggle") playback.playing = !playback.playing;
    if (args.action === "loop") playback.looping = !!args.value;
    if (args.action === "volume") playback.volume = Number(args.value);
    if (args.action === "seek") playback.position = Number(args.value);
    last = performance.now();
    return null;
  }
  if (command === "remote_request" && args.path === "/v1/ai/chat") {
    // UI preview only: a canned answer, with real searches over the fixtures.
    const body = args.body as { messages: { content: string }[]; protocol?: number; toolRounds?: { calls: { name: string }[]; results: { refs?: string[] }[] }[] };
    const asked = body.messages.at(-1)!.content;
    await new Promise((done) => setTimeout(done, 700));
    if (/error|พัง/i.test(asked)) throw new Error("The model returned an answer the server cannot use");
    const none = { kind: null, genres: [], types: [], instruments: [], bpmMin: null, bpmMax: null, key: null, text: "" };
    if (body.protocol === 2) return previewSkills(asked, body.toolRounds ?? []);
    if (/เทคนิค|tip/i.test(asked)) return { reply: "ตัดย่านต่ำของเบสลงเล็กน้อยตรงจังหวะที่คิกลง แล้วใช้ sidechain สั้นๆ ให้คิกโผล่ชัด", play: false, searches: [] };
    return {
      reply: "เริ่มจากกลองที่จังหวะแน่น แล้ววางเบสหนาๆ ไว้ข้างใต้ ลองฟังสองกลุ่มนี้ก่อน",
      play: /เปิด|play/i.test(asked),
      searches: [
        { title: "กลองจังหวะแน่น", filters: { ...none, instruments: ["Drums"] } },
        { title: "เบสหนาๆ", filters: { ...none, instruments: ["Bass"], bpmMin: 120, bpmMax: 128, key: "A minor", text: "deep" } },
      ],
    };
  }
  if (command === "remote_request" && args.path === "/v1/ai/chat/feedback") return { ok: true };
  if (command === "music_find_song" || command === "music_charts") return { songs: [PREVIEW_SONG, { ...PREVIEW_SONG, ref: "song:2", id: 2, title: "Save Your Tears", seconds: 215 }] };
  if (command === "music_song") return { ...PREVIEW_SONG, genres: ["Pop", "R&B"], label: "Republic Records" };
  if (command === "music_analyze_preview") return { ref: String(args.song), bpm: 171.2, key: "F minor", keySecond: "C# major", keyConfidence: 0.82, keyWindows: 6, keyAgreeing: 5, seconds: 30, source: "preview" };
  if (command === "remote_request" && args.path === "/v1/ai/web/search") {
    // UI preview only: what a search gives back, for one song and for one question.
    await new Promise((done) => setTimeout(done, 1600));
    const { query, more = [] } = args.body as { query: string; more?: string[] };
    const page = (title: string, url: string, text: string | null, published: string | null = null) => ({ title, url, snippet: "", published, text });
    const copy = "Blinding Lights is a song by The Weeknd. Key: C♯/D♭ Major. 171 BPM. Camelot 3B";
    return {
      query, queries: [query, ...more], provider: "preview", summary: null,
      results: /blinding/i.test(query)
        ? [page("Key & BPM for Blinding Lights by The Weeknd", "https://tunebat.com/Info/Blinding-Lights", copy), page("BPM for Blinding Lights by The Weeknd", "https://songbpm.com/@the-weeknd/blinding-lights", copy), page("Blinding Lights - Wikipedia", "https://en.wikipedia.org/wiki/Blinding_Lights", "Blinding Lights by the Weeknd is written in the key of F minor with a tempo of 171 beats per minute", "2026-11-02")]
        : [page("Why is the sky blue?", "https://spaceplace.nasa.gov/blue-sky/", "Rayleigh scattering", "2025-06-14"), page("Rayleigh scattering - Wikipedia", "https://en.wikipedia.org/wiki/Rayleigh_scattering", "scattering"), page("ทำไมท้องฟ้ายามเย็นถึงเป็นสีส้ม", "https://www.example.co.th/sky", null), page("Sunset colours explained", "https://www.metoffice.gov.uk/weather/sunset", null), page("Colours of the sky", "https://www.example.org/sky", null)],
    };
  }
  if (command === "remote_request" && args.path === "/v1/ai/web/read") return { url: "", title: "", text: "Rayleigh scattering", provider: "preview" };
  if (command === "remote_request" && args.path === "/v1/ai/image") {
    await new Promise((done) => setTimeout(done, 2500));
    const sea = `<svg xmlns="http://www.w3.org/2000/svg" width="1024" height="1024"><defs><linearGradient id="s" x2="0" y2="1"><stop stop-color="#2b1a5a"/><stop offset=".6" stop-color="#ff7a59"/><stop offset="1" stop-color="#ffc26b"/></linearGradient></defs><rect width="1024" height="1024" fill="url(#s)"/><circle cx="512" cy="560" r="230" fill="#ffdf8a"/><rect y="600" width="1024" height="424" fill="#3b1f5e"/><g fill="#ff9e6b" opacity=".7">${[620, 660, 710, 770, 840].map((y, i) => `<rect x="${380 - i * 30}" y="${y}" width="${264 + i * 60}" height="${10 + i * 3}" rx="6"/>`).join("")}</g></svg>`;
    return { prompt: "", images: [{ src: `data:image/svg+xml,${encodeURIComponent(sea)}` }], model: "preview" };
  }
  if (command === "assistant_picture_save") return "~/Pictures/R9 picture.png";
  if (command === "assistant_picture_keep") return null;
  if (command === "music_artist") return { ref: "artist:1", id: 1, name: "The Weeknd", picture: PREVIEW_SONG.cover, fans: 2400000, top: [PREVIEW_SONG] };
  if (command === "music_similar_artists") return { artists: ["Dua Lipa", "Doja Cat", "Bruno Mars", "SZA"].map((name, i) => ({ ref: `artist:${i + 2}`, id: i + 2, name, picture: PREVIEW_SONG.cover })) };
  if (command === "music_analyze_file") return { bpm: 124, key: "A minor", seconds: 192.4, lufs: -9.2, peakDb: -0.4, rate: 44100, channels: 2, source: "file" };
  if (command === "music_play_preview") return { playing: false, position: 0, duration: 30 };
  if (command === "assistant_history_list") return [...previewChats.values()].map((c) => ({ id: c.id, title: c.title, updated: c.updated, turns: c.turns.length })).sort((a, b) => b.updated - a.updated);
  if (command === "assistant_history_open") return structuredClone(previewChats.get(String(args.id)));
  if (command === "assistant_history_save") { const c = structuredClone(args.conversation) as PreviewChat; previewChats.set(c.id, c); return null; }
  if (command === "assistant_history_delete") { previewChats.delete(String(args.id)); return null; }
  if (command === "assistant_history_clear") { previewChats.clear(); return null; }
  if (command === "remote_request" && args.method === "GET") {
    const path = String(args.path);
    if(path==="/v1/capabilities") return {capabilities:["archive-inspector"],apiRevision:"owner-ui-v2"};
    // UI preview only: sample "inspired" collections to showcase the artist pages.
    if (path.endsWith("/matching-packs")) {
      return { basis: "sounds", packs: packs.slice(0, 8).map((p, i) => ({ id: p.id, title: p.name, match: 94 - i * 4, sounds: p.count })) };
    }
    if (path === "/v1/artists" || path.startsWith("/v1/artists/")) {
      // Abstract generated "photos" (no real artist imagery in the UI preview).
      const photo = (a: string, b: string, c: string) =>
        "data:image/svg+xml;utf8," + encodeURIComponent(`<svg xmlns="http://www.w3.org/2000/svg" width="2400" height="1350" viewBox="0 0 2400 1350"><defs><radialGradient id="g" cx="70%" cy="35%" r="80%"><stop offset="0" stop-color="${a}"/><stop offset=".5" stop-color="${b}"/><stop offset="1" stop-color="#07061a"/></radialGradient></defs><rect width="2400" height="1350" fill="url(#g)"/><circle cx="1700" cy="520" r="360" fill="${c}" opacity=".35"/><circle cx="900" cy="980" r="520" fill="${a}" opacity=".18"/></svg>`);
      const all = [
        { slug: "preview-artist", name: "Aurora Lane", kind: "official", tagline: "Preview of an official page: owner-uploaded photos slide behind the name.", genres: ["Melodic Dubstep", "Future Bass"], palette: ["#FF7AB6", "#8B7BFF", "#7CF0D6"], heroImage: "",
          images: [photo("#ff7ab6", "#5a2a8a", "#ffd27a"), photo("#7cf0d6", "#1d4f7a", "#8b7bff"), photo("#ffb23f", "#7a2a3a", "#ff7ab6")],
          packIds: packs.slice(0, 2).map((p) => p.id), signatureIds: sounds.slice(18, 24).map((s) => s.id), bio: "Preview bio text written by the owner.", links: [] },
        { slug: "melodic-bass", name: "Melodic Bass", kind: "inspired", tagline: "Soaring leads, emotional chords, huge drops.", genres: ["Melodic Bass", "Future Bass"], palette: ["#8B7BFF", "#7CF0D6", "#FFB23F"], heroImage: "", packIds: packs.slice(0, 3).map((p) => p.id), signatureIds: sounds.slice(0, 6).map((s) => s.id) },
        { slug: "cinematic-edm", name: "Cinematic EDM", kind: "inspired", tagline: "Epic risers and widescreen pads.", genres: ["Cinematic", "Progressive"], palette: ["#FF7A5A", "#FFB23F", "#8B7BFF"], heroImage: "", packIds: packs.slice(3, 5).map((p) => p.id), signatureIds: sounds.slice(6, 12).map((s) => s.id) },
        { slug: "dreamy-pop", name: "Dreamy Pop", kind: "inspired", tagline: "Airy vocals and glassy plucks.", genres: ["Pop", "Chill"], palette: ["#7CF0D6", "#FF9ECF", "#8B7BFF"], heroImage: "", packIds: packs.slice(5, 7).map((p) => p.id), signatureIds: sounds.slice(12, 18).map((s) => s.id) },
      ];
      if (path === "/v1/artists") return { artists: all };
      const one = all.find((a) => path.endsWith(a.slug)) ?? all[0];
      return { ...one, dna: { instruments: { Synth: 42, Drums: 21, Vocals: 12, Bass: 9, FX: 6 }, characters: { bright: 20, tonal: 18, punchy: 9 }, kinds: { loop: 30 } } };
    }
    if (path === "/v1/categories")
      return {
        categories: [
          { id: "cat-drums", parentId: null, name: "Drums" },
          { id: "cat-kick", parentId: "cat-drums", name: "Kick" },
          { id: "cat-house", parentId: null, name: "Thai House" },
        ],
      };
  }
  if (command === "open_admin_web") { window.open("https://admin.r9clubradio.com", "_blank", "noopener"); return null; }
  if (command === "cancel_sample_drag") return null;
  if (command.startsWith("stem")) return previewStems(command, args);
  return readonly();
}

// UI preview of the Stems page: installed engine, one finished split.
const stemPlayer = { playing: false, position: 0, duration: 212.4, tracks: 5, looping: false };
function previewPeaks(seed: number, bins = 900) {
  return Array.from({ length: bins }, (_, i) => {
    const beat = Math.abs(Math.sin((i + seed * 7) * (0.21 + seed * 0.03)));
    const swell = 0.45 + 0.4 * Math.sin(i / (60 + seed * 9));
    return Math.min(1, Math.max(0.04, beat * swell + 0.08 * ((i * (seed + 3)) % 7) / 7));
  });
}
const STEM_NAMES = ["drums", "bass", "instruments", "vocals", "residual"];
function previewThumbs(seed: number) {
  return Object.fromEntries(
    STEM_NAMES.map((name, i) => [name, previewPeaks(seed + i, 64).map((v) => (name === "residual" ? v * 0.35 : v))]),
  );
}
const stemsFolder = "/Users/you/Music/R9 CLOUD/Stems";
let previewHistory: {
  folder: string; title: string; created: string; stems: number;
  names: string[]; duration: number; hq: boolean; thumbs: Record<string, number[]>;
}[] = [
  ["Midnight Drive", 1, 212.4, false, 5],
  ["Sunset Boulevard (Extended Mix)", 2, 384.1, true, 5],
  ["Lo-fi Rain Session", 3, 158.0, false, 4],
  ["เพลงรักฤดูหนาว", 4, 241.7, true, 5],
  ["Bangkok Nights", 5, 199.2, false, 3],
].map(([title, day, duration, hq, count]) => ({
  folder: `${stemsFolder}/${title}`,
  title: String(title),
  created: new Date(Date.now() - Number(day) * 86_400_000 * 1.7).toISOString(),
  stems: Number(count),
  names: STEM_NAMES.slice(0, Number(count) === 3 ? 2 : Number(count)).concat(Number(count) === 3 ? ["vocals"] : []),
  duration: Number(duration),
  hq: Boolean(hq),
  thumbs: previewThumbs(Number(day) * 3),
}));
function previewStems(command: string, args: Record<string, unknown>) {
  const folder = "/Users/you/Music/R9 CLOUD/Stems/Midnight Drive";
  const set = {
    folder,
    title: "Midnight Drive",
    hq: false,
    created: new Date().toISOString(),
    stems: ["drums", "bass", "instruments", "vocals", "residual"].map((name, i) => ({
      name,
      path: `${folder}/${name}.wav`,
      peaks: previewPeaks(i + 1),
      duration: 212.4,
    })),
  };
  if (command === "stems_status")
    return { installed: true, runtime: true, model: true, platform: "macos-aarch64", supported: true };
  if (command === "stems_history") return previewHistory.map((h) => ({ ...h }));
  if (command === "stems_delete") {
    previewHistory = previewHistory.filter((h) => h.folder !== args.folder);
    return null;
  }
  if (command === "stems_reveal") return null;
  if (command === "stems_job") return null;
  if (command === "stems_open") {
    const item = previewHistory.find((h) => h.folder === args.folder);
    return item ? { ...set, folder: item.folder, title: item.title, hq: !!item.hq } : set;
  }
  if (command === "stems_pick_file") return "/Users/you/Music/Midnight Drive.wav";
  if (command === "stems_start") {
    // Simulate a job so the top-bar indicator and progress sweep can be previewed.
    const jobId = crypto.randomUUID();
    const song = String(args.path ?? "").split("/").pop() ?? "Song";
    const steps: [string, number, number][] = [
      ["decoding", 0, 0],
      ["loading", 0, 12],
      ...Array.from({ length: 12 }, (_, i) => ["separating", i + 1, 12] as [string, number, number]),
      ["writing", 12, 12],
    ];
    void import("../pages/stems/stemsJob").then(({ applyProgress }) => {
      steps.forEach(([stage, done, total], i) =>
        setTimeout(() => applyProgress({ jobId, stage: stage as never, done, total, song }), 400 + i * 450),
      );
      setTimeout(() => {
        const result = { ...set, title: song.replace(/\.[^.]+$/, ""), created: new Date().toISOString() };
        previewHistory = [
          { folder: result.folder + " (new)", title: result.title, created: result.created, stems: 5,
            names: [...STEM_NAMES], duration: 212.4, hq: false, thumbs: previewThumbs(9) },
          ...previewHistory,
        ];
        applyProgress({ jobId, stage: "done", song, result });
      }, 400 + steps.length * 450);
    });
    return jobId;
  }
  if (command === "stem_player_load") return { ...stemPlayer };
  if (command === "stem_player_status") {
    if (stemPlayer.playing) stemPlayer.position = (stemPlayer.position + 0.08) % stemPlayer.duration;
    return { ...stemPlayer };
  }
  if (command === "stem_player_control") {
    const action = String(args.action);
    if (action === "toggle") stemPlayer.playing = !stemPlayer.playing;
    if (action === "play") stemPlayer.playing = true;
    if (action === "pause") stemPlayer.playing = false;
    if (action === "seek") stemPlayer.position = Number(args.value) || 0;
    if (action === "loop") stemPlayer.looping = Number(args.value) !== 0;
    return { ...stemPlayer };
  }
  return null;
}
