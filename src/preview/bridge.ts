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
].map(([id, name, color, genre]) => ({ id, name, color, genre, count: 24 }));
const instruments = ["Drums", "Bass", "Synth", "Keys", "Percussion", "FX"];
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
    cloudState: i % 3 === 0 ? "downloaded" : "online",
    createdAt: 1700000000000 + i,
  };
});
let settings: Settings = {
  reduceMotion: false,
  reduceTransparency: false,
  language: "th",
  theme: "dark",
  density: "comfortable",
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
export async function previewCall(
  command: string,
  args: Record<string, unknown>,
): Promise<unknown> {
  const params = new URLSearchParams(location.search);
  const fixture = params.get("state");
  if (command === "get_settings") return { ...settings };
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
              (!q.categoryId ||
                s.categoryIds?.includes(String(q.categoryId))) &&
              (!q.instrument || q.instrument === s.instrument) &&
              (!q.genre || q.genre === s.genre) &&
              (!q.kind || q.kind === s.kind) &&
              (!q.downloaded || s.ready) &&
              (!q.tag || s.tags.includes(String(q.tag))) &&
              (!q.keyRoot || s.key?.startsWith(String(q.keyRoot) + " ")) &&
              (!q.keyMode || s.key?.endsWith(" " + String(q.keyMode))) &&
              (!q.key || q.key === s.key) &&
              (!q.bpmMin || s.bpm! >= Number(q.bpmMin)) &&
              (!q.bpmMax || s.bpm! <= Number(q.bpmMax)),
          );
    const sorted = [...filtered].sort((a, b) =>
      q.sort === "name"
        ? a.name.localeCompare(b.name)
        : q.sort === "bpm"
          ? a.bpm! - b.bpm!
          : q.sort === "duration"
            ? a.duration - b.duration
            : b.createdAt - a.createdAt,
    );
    return {
      total: sorted.length,
      samples: sorted.slice(Number(q.offset ?? 0), Number(q.offset ?? 0) + 100),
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
      vaultPath: "~/Music/SampleVault/Library",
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
    const chipRows = rows.filter((r) => pass(r, "types"));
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
  if (command === "remote_request" && args.method === "GET") {
    const path = String(args.path);
    if (path.startsWith("/v1/admin/sampledrive?")) return {
      connected: false, total: 2,
      roots: [{ id: "root_main", name: "R9CLUB-STORE", primary: true }],
      packs: [
        { id: 77682, title: "Wethesound Arabian Night WAV", size: "201.00 MB", url: "https://www.sampledrive.org/wethesound-arabian-night-wav/", download: "", direct: "", category: "Sample Packs" },
        { id: 77680, title: "Studio Drums — Sample Pack", size: "420 MB", url: "https://www.sampledrive.org/", download: "", direct: "", category: "Sample Packs" },
      ],
      jobs: [{ id: "preview-sampledrive-job", postId: 77680, rootId: "root_main", title: "Studio Drums — Sample Pack", state: "running", phase: "upload", error: "", downloadedBytes: 420000000, totalBytes: 420000000, uploadedBytes: 160000000, completedFiles: 48, totalFiles: 120 }],
    };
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
    if(path.startsWith("/v1/admin/drive/browse")) return {items:[{id:"root_main",name:"R9-CLOUD",folder:true,archive:false,rootId:"root_main",state:"imported",count:497,error:""}],nextPageToken:null};
    if (path === "/v1/admin/pack-management") return {packs:[{id:"preview-pack",title:"Brighter Days Future Bass Sample Pack",genre:"Future Bass",state:"published",sounds:497,presets:0,tags:["bright"],sources:[]}]};
    if (path.startsWith("/v1/admin/assets?") || path === "/v1/admin/assets") {
      const query = new URLSearchParams(path.split("?")[1]);
      const kind = query.get("kind");
      const text = query.get("text") ?? "";
      const offset = Number(query.get("offset") ?? 0);
      const rows =
        kind === "preset"
          ? []
          : sounds
              .filter((s) =>
                `${s.name} ${s.tags.join(" ")}`
                  .toLowerCase()
                  .includes(text.toLowerCase()),
              )
              .map((s) => ({
                ...s,
                assetKind: "sample",
                categoryIds: [],
                overriddenFields: [],
              }));
      return { assets: rows.slice(offset, offset + 100), total: rows.length };
    }
    if (path === "/v1/admin/categories" || path === "/v1/categories")
      return {
        categories: [
          { id: "cat-drums", parentId: null, name: "Drums" },
          { id: "cat-kick", parentId: "cat-drums", name: "Kick" },
          { id: "cat-house", parentId: null, name: "Thai House" },
        ],
      };
    if (path === "/v1/admin/drive/connection")
      return { configured: false, connected: false, source: "none" };
    if (path === "/v1/admin/archive-jobs")
      return {
        jobs: [
          {
            id: "preview-job",
            name: "DJLOY — Producer Kit.zip",
            state: "paused",
            phase: "upload",
            totalEntries: 248,
            completedEntries: 112,
            totalBytes: 2400000000,
            uploadedBytes: 1100000000,
            error: "",
          },
        ],
      };
    if (path.includes("/cover-candidates")) return { candidates: [] };
    if (args.path === "/v1/admin/sources/progress") return {checkedAt:Date.now(),roots:[{id:"root_main",name:"R9CLUB-STORE",enabled:true,phase:"publishing",known:true,total:1424,discovered:1424,completed:1178,pending:246,errors:0,foldersDone:38,foldersDiscovered:38,unknownArchives:0,ignoredArchives:0,packs:[{id:"demo-a",name:"Warm Analog Library",kind:"folder",total:800,completed:800,known:true,errors:0},{id:"demo-b",name:"Drum Essentials.zip",kind:"zip",total:624,completed:378,known:true,errors:0}]}]};
    if (args.path === "/v1/admin/sources")
      return {
        configured: false,
        pollSeconds: 30,
        roots: [
          {
            id: "root_main",
            name: "R9CLUB-STORE",
            primary: true,
            enabled: true,
            autoZip: true,
            zipMode: "extract-drive",
            initialized: true,
            lastScan: Date.now() - 10000,
            files: 1424,
          },
          {
            id: "root_extra",
            name: "Archive Sessions",
            primary: false,
            enabled: false,
            autoZip: false,
            initialized: true,
            lastScan: Date.now() - 100000,
            files: 768,
          },
        ],
        jobs: [],
        resources: [],
      };
    if (args.path === "/v1/admin/users")
      return {
        users: [
          { id: "customer", email: "producer@example.com", status: "pending" },
          { id: "approved", email: "studio@example.com", status: "active" },
        ],
      };
    if (args.path === "/v1/admin/audit")
      return {
        events: [
          {
            id: "1",
            action: "source.added",
            reason: "Owner authorized workspace publication",
            actorId: "owner-fixture",
            createdAt: Date.now() - 3600000,
          },
        ],
      };
  }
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
const stemsFolder = "/Users/you/Music/SampleVault/Stems";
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
  const folder = "/Users/you/Music/SampleVault/Stems/Midnight Drive";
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
