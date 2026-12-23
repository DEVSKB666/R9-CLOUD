import { readCached } from "../lib/remoteCache";
import { lazy, Suspense, useEffect, useRef, useState, type ReactNode } from "react";
import { AnimatePresence, motion } from "motion/react";
import { Toaster } from "../components/ui/Toaster";
import {
  AudioLines,
  Bell,
  ChevronLeft,
  Cloud,
  CloudOff,
  Download,
  CircleAlert,
  Heart,
  ExternalLink,
  FolderOpen,
  Info,
  KeyboardMusic,
  Layers,
  LoaderCircle,
  Maximize2,
  Megaphone,
  Menu,
  PictureInPicture2,
  Music2,
  Package,
  PanelLeft,
  RefreshCw,
  Search,
  Settings2,
  ShieldCheck,
  SlidersHorizontal,
  Sparkles,
  Wand2,
  X,
} from "lucide-react";
import { useWorkspace, type Workspace } from "../hooks/useWorkspace";
import { AiSearchButton, useAiSearch } from "./shell/AiSearch";
import { setAiResult } from "../lib/search/aiSearch";
import { useDelivery } from "../hooks/useDelivery";
import { onSignInNeeded } from "../lib/account";
import { useWindowLayout } from "../hooks/useWindowLayout";
import { controlPlayback, usePlayback } from "../hooks/playback";
import { useEffects } from "../motion/EffectsProvider";
const Aurora = lazy(() => import("../components/reactbits/Aurora"));
import { AnimatedList, ClickSpark, Dock, GradientText, ShinyText } from "../components/reactbits";
import { brand } from "../launch/members";
// Settings and sign-in load on demand so the library opens fast.
const SettingsPage = lazy(() => import("../pages/settings/SettingsPage").then((m) => ({ default: m.SettingsPage })));
const SignIn = lazy(() => import("../pages/auth/SignIn").then((m) => ({ default: m.SignIn })));
const StemsPage = lazy(() => import("../pages/stems/StemsPage"));
const ChordsPage = lazy(() => import("../pages/chords/ChordsPage"));
const StudioPage = lazy(() => import("../pages/studio/StudioPage"));
const ProjectsPage = lazy(() => import("../pages/projects/ProjectsPage"));
const PackGallery = lazy(() => import("../pages/packs/PackGallery").then((m) => ({ default: m.PackGallery })));
const ArtistsPage = lazy(() => import("../pages/artists/Artists").then((m) => ({ default: m.ArtistsPage })));
const DownloadsPage = lazy(() => import("../pages/downloads/DownloadsPage"));
import { t } from "../lib/i18n";
import { StemsJobIndicator } from "../pages/stems/StemsJobIndicator";
import { ensureStemsListener, onStemsDone } from "../pages/stems/stemsJob";
import { bytes, isUiPreview, openAdminWeb } from "../lib/api";
import type { Page, Sample } from "../lib/types";
import { PackArt } from "../components/ui/Waveform";
import { Avatar } from "../components/ui/Avatar";
import { LibraryView } from "../pages/library/LibraryView";
import { Player } from "./shell/Player";
import { Inspector } from "./shell/Inspector";
import { MediaCatalogPage } from "../pages/media/MediaCatalog";
import { UpdateBanner } from "./shell/UpdateBanner";
import { RequiredUpdate } from "./shell/RequiredUpdate";
import { WindowControls } from "./shell/WindowControls";
import { CommandPalette } from "./shell/CommandPalette";
import {
  GlassPopover,
  IconButton,
  Sheet,
} from "../components/ui/Primitives";
export default function App() {
  const w = useWorkspace();
  const delivery = useDelivery(w.notify, w.refreshAll);
  const layout = useWindowLayout();
  const [signIn, setSignIn] = useState(false),
    [sidebarOpen, setSidebarOpen] = useState(false),
    [collapsed, setCollapsed] = useState(false),
    [inspectorOpen, setInspectorOpen] = useState(false),
    [notificationsOpen, setNotificationsOpen] = useState(false),
    [paletteOpen, setPaletteOpen] = useState(false);
  // What a guest was doing when asked to sign in; it continues afterwards.
  const afterSignIn = useRef<(() => void) | undefined>(undefined);
  useEffect(
    () =>
      onSignInNeeded((retry) => {
        afterSignIn.current = retry;
        setSignIn(true);
      }),
    [],
  );
  const searchRef = useRef<HTMLInputElement>(null);
  const ai = useAiSearch(w);
  const soundsPage = w.page === "library" || w.page === "favorites";
  const inlineInspector =
    soundsPage && layout.mode === "wide" && inspectorOpen && !!w.selected;
  const navigate = (page: Page) => {
    w.navigate(page);
    setSidebarOpen(false);
    setInspectorOpen(false);
  };
  // Stem separation keeps running while the user browses other pages.
  const pageRef = useRef(w.page);
  pageRef.current = w.page;
  const notifyRef = useRef(w.notify);
  notifyRef.current = w.notify;
  useEffect(() => {
    ensureStemsListener();
    return onStemsDone((set) => {
      if (pageRef.current !== "stems") notifyRef.current(`${t("Stems ready")}: ${set.title}`);
    });
  }, []);
  const details = (sample: Sample) => {
    w.setSelected(sample);
    setInspectorOpen(true);
  };
  useEffect(() => {
    const handler = (e: KeyboardEvent) => {
      if ((e.target as HTMLElement).closest("[role=dialog],[role=menu]"))
        return;
      // "/" focuses the search box (⌘K opens the command palette).
      if (e.key === "/" && !(e.target as HTMLElement).closest("input,textarea,select")) {
        e.preventDefault();
        searchRef.current?.focus();
        return;
      }
      if (
        (e.metaKey || e.ctrlKey) &&
        e.key.toLowerCase() === "k" &&
        w.preferences?.keyboardShortcuts !== false
      ) {
        e.preventDefault();
        setPaletteOpen(true);
        return;
      }
      if (w.preferences?.keyboardShortcuts === false) return;
      // A row's own Space handler already played or paused.
      if (e.defaultPrevented) return;
      // Space plays and pauses everywhere except where it types or changes a
      // control. Plain buttons (the sidebar, Settings tabs) are left out on
      // purpose: focus stays on the button just clicked, and Space pressed it
      // again instead of playing. Enter still presses a focused button.
      if (
        (e.target as HTMLElement).closest(
          "input,textarea,select,[contenteditable=true],[role=slider],[role=switch],[role=checkbox],[role=radio],[role=option],[role=dialog],[role=menu],[role=listbox]",
        )
      )
        return;
      if (e.code === "Space" && !signIn && !sidebarOpen) {
        e.preventDefault();
        void controlPlayback("toggle").catch(w.fail);
      }
    };
    window.addEventListener("keydown", handler);
    return () => window.removeEventListener("keydown", handler);
  }, [w.preferences?.keyboardShortcuts, w.fail, signIn, sidebarOpen]);
  useEffect(() => {
    if (layout.mode === "wide") setSidebarOpen(false);
  }, [layout.mode]);

  return (
    <ClickSpark>
    <NightStage />
    <div
      className="app"
      data-layout={layout.mode}
      data-companion={layout.companion}
      data-sidebar-collapsed={collapsed}
      data-inspector={inlineInspector}
    >
      <span id="drag-help" className="sr-only">
        {t(
          "Press Enter to prepare the original. Export is available in Sound actions.",
        )}
      </span>
      <a className="skip-link" href="#main-content">
        {t("Skip to content")}
      </a>
      <header className="window-chrome" data-tauri-drag-region>
        <div className="window-chrome-left">
          <span className="traffic-light-inset" aria-hidden="true" />
          <IconButton
            label="Toggle sidebar"
            onClick={() =>
              layout.width >= 1024
                ? setCollapsed((v) => !v)
                : setSidebarOpen((v) => !v)
            }
          >
            {layout.mode === "companion" ? (
              <Menu size={18} />
            ) : (
              <PanelLeft size={18} />
            )}
          </IconButton>
          {/* macOS: centred over the window; Windows: beside the app icon, left. */}
          <span className="window-label" data-tauri-drag-region>
            <img className="window-icon" src={brand.mark} alt="" draggable={false} data-tauri-drag-region />
            <GradientText>R9-CLOUD</GradientText>
          </span>
        </div>
        {/* The empty middle of the bar drags the window (double-click maximizes). */}
        <div className="window-drag-fill" data-tauri-drag-region aria-hidden="true" />
        <div className="window-chrome-right">
          {isUiPreview && <span className="preview-label">UI Preview</span>}
          <IconButton
            label={layout.companion ? "Exit Companion" : "Companion Mode"}
            disabled={layout.changing}
            onClick={() => void layout.toggleCompanion().catch(w.fail)}
          >
            {layout.companion ? (
              <Maximize2 size={16} />
            ) : (
              <PictureInPicture2 size={16} />
            )}
          </IconButton>
          <WindowControls />
        </div>
      </header>
      <aside className="sidebar">
        <Sidebar
          w={w}
          navigate={navigate}
          signIn={() => setSignIn(true)}
          openPack={(id) => {
            w.openPack(id);
            setSidebarOpen(false);
          }}
        />
      </aside>
      <div className="main-column">
        <div className="topbar">
          <IconButton
            label="Back to library"
            className="back-button"
            onClick={() => navigate("library")}
          >
            <ChevronLeft size={20} />
          </IconButton>
          <div className="search-box">
            <Search size={17} />
            <input
              ref={searchRef}
              type="search"
              aria-label={t(w.page === "midi" ? "Search MIDI" : w.page === "presets" ? "Search presets" : "Search sounds")}
              placeholder={t(w.page === "midi" ? "Search MIDI files and packs" : w.page === "presets" ? "Search presets, packs and plugins" : "Search sounds, packs and instruments")}
              value={w.search}
              onChange={(e) => w.searchFor(e.target.value)}
              onKeyDown={(e) => {
                // Enter on a sentence asks the AI for filters; short searches already run as you type.
                if (e.key === "Enter" && ai.ready && w.page !== "midi" && w.page !== "presets") {
                  e.preventDefault();
                  void ai.run();
                }
              }}
            />
            {w.page !== "midi" && w.page !== "presets" && <AiSearchButton {...ai} />}
            {w.search ? (
              <IconButton label="Clear search" onClick={() => { setAiResult(null); w.searchFor(""); }}>
                <X size={14} />
              </IconButton>
            ) : (
              <kbd>⌘ K</kbd>
            )}
          </div>
          <div className="topbar-actions">
            {w.syncProgress && (
              <span className="muted-text" role="status">
                {t("Loading library")} {w.syncProgress.done.toLocaleString()}
                {w.syncProgress.total ? ` / ${Math.max(w.syncProgress.total, w.syncProgress.done).toLocaleString()}` : ""}
              </span>
            )}
            <StemsJobIndicator onOpen={() => navigate("stems")} />
            <IconButton
              label={
                w.connection === "unavailable"
                  ? "Cloud library unavailable · retry sync"
                  : w.connection === "offline"
                    ? "Offline · retry sync"
                    : "Sync library"
              }
              disabled={w.syncing || !!w.syncProgress}
              className={w.connection === "offline" || w.connection === "unavailable" ? "is-offline" : ""}
              onClick={() => void w.sync()}
            >
              {w.syncing || w.syncProgress ? (
                <LoaderCircle size={17} className="spin" />
              ) : w.connection === "offline" ? (
                <CloudOff size={18} />
              ) : w.connection === "unavailable" ? (
                <CircleAlert size={18} />
              ) : (
                <RefreshCw size={17} />
              )}
            </IconButton>
            <GlassPopover
              label="Notifications"
              open={notificationsOpen}
              onOpenChange={(open) => {
                setNotificationsOpen(open);
                if (open) void w.loadNotifications(true);
              }}
              className="notification-popover"
              trigger={
                <IconButton
                  label="Notifications"
                  className="notification-button"
                >
                  <Bell size={18} />
                  {w.notifications.some((n) => !n.read) && <i />}
                </IconButton>
              }
            >
              {w.notifications.length ? (
                <AnimatedList className="notification-list">
                  {w.notifications.map((n) => {
                    const pack = n.pack ? w.packs.find((p) => p.name === n.pack || p.id === n.pack) : undefined;
                    return (
                      <article
                        key={n.id}
                        className={pack ? "is-pack" : undefined}
                        role={pack ? "button" : undefined}
                        tabIndex={pack ? 0 : undefined}
                        onClick={pack ? () => { setNotificationsOpen(false); w.openPack(pack.id); } : undefined}
                        onKeyDown={pack ? (e) => { if (e.key === "Enter" || e.key === " ") { e.preventDefault(); setNotificationsOpen(false); w.openPack(pack.id); } } : undefined}
                      >
                        {pack ? (
                          <span className="notification-art">
                            <PackArt small color={pack.color} name={pack.name} coverAssetId={pack.coverAssetId} />
                          </span>
                        ) : (
                          <span className="notification-icon">
                            {n.kind ? <Megaphone size={16} /> : <Package size={16} />}
                          </span>
                        )}
                        <div>
                          <strong>{n.kind ? n.title : n.pack ? n.pack : t(n.title)}</strong>
                          <p>{n.kind ? n.body : n.pack ? `${t(n.title)} · ${notificationBody(n.body)}` : notificationBody(n.body)}</p>
                          <time>
                            {new Date(n.createdAt).toLocaleString(
                              w.preferences?.language === "th" ? "th-TH" : "en",
                            )}
                          </time>
                        </div>
                      </article>
                    );
                  })}
                </AnimatedList>
              ) : (
                <div className="popover-empty">
                  <Bell size={24} />
                  <strong>{t("All caught up")}</strong>
                  <p>{t("New packs will appear here automatically.")}</p>
                </div>
              )}
            </GlassPopover>
            <span className="toolbar-divider" />
            <IconButton
              label="Sound details"
              data-inspector-trigger
              aria-pressed={inspectorOpen}
              disabled={!soundsPage || !w.selected}
              className={inspectorOpen ? "active" : ""}
              onClick={() => setInspectorOpen((v) => !v)}
            >
              <Info size={18} />
            </IconButton>
          </div>
        </div>
        <main
          className={`content ${soundsPage ? "content-library" : ""}`}
          id="main-content"
          tabIndex={-1}
        >
          <PageTransition id={soundsPage ? "sounds" : w.page}>
          {soundsPage ? (
            <LibraryView w={w} delivery={delivery} onDetails={details} />
          ) : w.page === "artists" ? (
            <Suspense fallback={<LoaderCircle className="spin page-loading" aria-label={t("Loading…")} />}>
              <ArtistsPage w={w} />
            </Suspense>
          ) : w.page === "packs" ? (
            <Suspense fallback={<LoaderCircle className="spin page-loading" aria-label={t("Loading…")} />}>
              <PackGallery w={w} />
            </Suspense>
          ) : w.page === "presets" || w.page === "midi" ? (
            <MediaCatalogPage w={w} kind={w.page === "midi" ? "midi" : "preset"} />
          ) : w.page === "stems" ? (
            <Suspense fallback={<LoaderCircle className="spin page-loading" aria-label={t("Loading…")} />}>
              <StemsPage notify={w.notify} />
            </Suspense>
          ) : w.page === "chords" ? (
            <Suspense fallback={<LoaderCircle className="spin page-loading" aria-label={t("Loading…")} />}>
              <ChordsPage notify={w.notify} />
            </Suspense>
          ) : w.page === "studio" ? (
            <Suspense fallback={<LoaderCircle className="spin page-loading" aria-label={t("Loading…")} />}>
              <StudioPage w={w} />
            </Suspense>
          ) : w.page === "projects" ? (
            <Suspense fallback={<LoaderCircle className="spin page-loading" aria-label={t("Loading…")} />}>
              <ProjectsPage notify={w.notify} signedIn={w.session.authenticated} onSignIn={() => setSignIn(true)} />
            </Suspense>
          ) : w.page === "downloads" ? (
            <Suspense fallback={<LoaderCircle className="spin page-loading" aria-label={t("Loading…")} />}>
              <DownloadsPage notify={w.notify} />
            </Suspense>
          ) : (
            <div className="page-layout">
              <Suspense fallback={<LoaderCircle className="spin page-loading" aria-label={t("Loading…")} />}>
              <SettingsPage
                notify={w.notify}
                supportEmail={w.supportEmail}
                stats={w.stats}
                session={w.session}
                onSignIn={() => setSignIn(true)}
                refreshSession={w.refreshSession}
                refresh={w.refreshStats}
                syncing={w.syncing || !!w.syncProgress}
                onFullSync={() => void w.sync(true)}
              />
              </Suspense>
            </div>
          )}
          </PageTransition>
        </main>
        {w.maintenance?.enabled && <div className="approval-banner" role="status">
          <CircleAlert size={16} />
          <span>{w.maintenance.message || t("Cloud services are temporarily under maintenance.")}</span>
        </div>}
        {!w.maintenance?.enabled && w.serviceStatus === "degraded" && <div className="approval-banner" role="status">
          <CircleAlert size={16} />
          <span>{t("Some cloud services are having trouble. Your local library keeps working, and the team has been alerted.")}</span>
        </div>}
        <UpdateBanner />
      <RequiredUpdate />
        {w.session.accessStatus === "pending" && (
          <div className="approval-banner">
            <ShieldCheck size={16} />
            <span>
              {t(
                "Your account is awaiting Owner approval. Preview sounds while you wait.",
              )}
            </span>
          </div>
        )}
      </div>
      <Player w={w} delivery={delivery} />
      {inlineInspector && w.selected && (
        <aside className="inspector">
          <Inspector
            inline
            sample={w.selected}
            w={w}
            delivery={delivery}
            onClose={() => setInspectorOpen(false)}
          />
        </aside>
      )}
      <Sheet
        open={soundsPage && inspectorOpen && !inlineInspector && !!w.selected}
        onOpenChange={setInspectorOpen}
        title="Sound details"
        returnFocusFallback={() =>
          document.querySelector<HTMLElement>("[data-inspector-trigger]")
        }
      >
        {w.selected && (
          <Inspector
            sample={w.selected}
            w={w}
            delivery={delivery}
            onClose={() => setInspectorOpen(false)}
          />
        )}
      </Sheet>
      <Sheet
        open={sidebarOpen}
        onOpenChange={setSidebarOpen}
        title="Your workspace"
        side="left"
        className="navigation-sheet"
      >
        <Sidebar
          w={w}
          navigate={navigate}
          signIn={() => {
            setSidebarOpen(false);
            setSignIn(true);
          }}
          openPack={(id) => {
            w.openPack(id);
            setSidebarOpen(false);
          }}
        />
      </Sheet>
      <Toaster />
      <CommandPalette w={w} open={paletteOpen} onClose={() => setPaletteOpen(false)} onSignIn={() => setSignIn(true)} />
      {layout.mode === "companion" && (
        <Dock
          items={[
            { label: t("All sounds"), icon: <AudioLines size={20} />, onClick: () => navigate("library"), active: w.page === "library" },
            { label: t("Favorites"), icon: <Heart size={20} />, onClick: () => navigate("favorites"), active: w.page === "favorites" },
            { label: t("Sample packs"), icon: <Package size={20} />, onClick: () => navigate("packs"), active: w.page === "packs" },
            { label: t("Project Library"), icon: <FolderOpen size={20} />, onClick: () => navigate("projects"), active: w.page === "projects" },
            { label: t("Presets"), icon: <SlidersHorizontal size={20} />, onClick: () => navigate("presets"), active: w.page === "presets" },
            { label: t("MIDI"), icon: <Music2 size={20} />, onClick: () => navigate("midi"), active: w.page === "midi" },
            { label: t("Stems"), icon: <Layers size={20} />, onClick: () => navigate("stems"), active: w.page === "stems" },
            { label: t("Chords from bass"), icon: <KeyboardMusic size={20} />, onClick: () => navigate("chords"), active: w.page === "chords" },
            { label: t("AI Studio"), icon: <Wand2 size={20} />, onClick: () => navigate("studio"), active: w.page === "studio" },
            { label: t("Downloads"), icon: <Download size={20} />, onClick: () => navigate("downloads"), active: w.page === "downloads" },
            { label: t("Settings"), icon: <Settings2 size={20} />, onClick: () => navigate("settings"), active: w.page === "settings" },
          ]}
        />
      )}
      {signIn && (
        <Suspense fallback={null}>
        <SignIn
          notify={w.notify}
          onClose={() => {
            afterSignIn.current = undefined;
            setSignIn(false);
          }}
          onSuccess={() => {
            const resume = afterSignIn.current;
            afterSignIn.current = undefined;
            setSignIn(false);
            void w.refreshSession().then(resume);
          }}
        />
        </Suspense>
      )}
    </div>
    </ClickSpark>
  );
}
/** Aurora backdrop that brightens and speeds up while a sound plays. */
function NightStage() {
  const { level, visible } = useEffects();
  const { playing } = usePlayback();
  return (
    <div className="night-stage" data-playing={playing} aria-hidden="true">
      <div className="night-stage-static" />
      {level === "full" && (
        <Suspense fallback={null}>
        <Aurora
          colorStops={playing ? ["#3A2E8C", "#7CF0D6", "#FFB23F"] : ["#2A2170", "#3A2E8C", "#FFB23F"]}
          amplitude={playing ? 1.35 : 0.85}
          blend={0.55}
          speed={playing ? 1.6 : 0.5}
          paused={!visible}
          still={!playing}
        />
        </Suspense>
      )}
    </div>
  );
}
function PageTransition({ id, children }: { id: string; children: ReactNode }) {
  const { level } = useEffects();
  if (level === "off") return <>{children}</>;
  const full = level === "full";
  return (
    <AnimatePresence mode="wait" initial={false}>
      <motion.div
        key={id}
        className="page-motion-box"
        initial={{ opacity: 0, y: full ? 12 : 0, filter: full ? "blur(6px)" : "blur(0px)" }}
        animate={{ opacity: 1, y: 0, filter: "blur(0px)" }}
        exit={{ opacity: 0, y: full ? -6 : 0, filter: full ? "blur(4px)" : "blur(0px)" }}
        transition={{ duration: 0.22, ease: [0.2, 0.8, 0.2, 1] }}
      >
        {children}
      </motion.div>
    </AnimatePresence>
  );
}
function NavLed({ active, id }: { active: boolean; id: string }) {
  if (!active) return null;
  return (
    <>
      <motion.span layoutId={`${id}-bg`} className="nav-active-bg" transition={{ type: "spring", stiffness: 420, damping: 34 }} />
      <motion.span layoutId={`${id}-led`} className="nav-led" transition={{ type: "spring", stiffness: 420, damping: 30 }} />
    </>
  );
}
function Sidebar({
  w,
  navigate,
  signIn,
  openPack,
}: {
  w: Workspace;
  navigate: (page: Page) => void;
  signIn: () => void;
  openPack: (id: string) => void;
}) {
  return (
    <div className="sidebar-content">
      <div className="brand brand-logo">
        <img className="brand-wordmark" src={brand.logo} alt="R9-CLOUD" draggable={false} />
        <img className="brand-r9" src={brand.mark} alt="R9-CLOUD" draggable={false} />
        <small>{t("A space for your sound")}</small>
      </div>
      <div className="sidebar-section-label">{t("Library")}</div>
      <nav className="primary-nav" aria-label={t("Your library")}>
        {(
          [
            {
              page: "library",
              label: "All sounds",
              Icon: AudioLines,
              count: w.packs.reduce((sum, pack) => sum + pack.count, 0),
            },
            {
              page: "favorites",
              label: "Favorites",
              Icon: Heart,
              count: w.stats.favorites ?? 0,
            },
            {
              page: "presets",
              label: "Presets",
              Icon: SlidersHorizontal,
              count: 0,
            },
            {
              page: "midi",
              label: "MIDI",
              Icon: Music2,
              count: 0,
            },
            {
              page: "packs",
              label: "Sample packs",
              Icon: Package,
              count: w.packs.length,
            },
            {
              page: "projects",
              label: "Project Library",
              Icon: FolderOpen,
              count: 0,
            },
            {
              page: "artists",
              label: "Artists",
              Icon: Sparkles,
              count: readCached<{ artists: unknown[] }>("/v1/artists")?.data.artists?.length ?? 0,
            },
            {
              page: "stems",
              label: "Stems",
              Icon: Layers,
              count: 0,
            },
            {
              page: "chords",
              label: "Chords from bass",
              Icon: KeyboardMusic,
              count: 0,
            },
            {
              page: "studio",
              label: "AI Studio",
              Icon: Wand2,
              count: 0,
            },
            {
              page: "downloads",
              label: "Downloads",
              Icon: Download,
              count: 0,
            },
          ] as const
        ).map(({ page, label, Icon, count }) => (
          <button
            key={page}
            className={`nav-item ${w.page === page ? "selected" : ""}`}
            onClick={() => navigate(page)}
            aria-current={w.page === page ? "page" : undefined}
            title={t(label)}
          >
            <NavLed active={w.page === page} id="nav" />
            <Icon size={19} />
            <span>{t(label)}</span>
            {count > 0 && <em>{count.toLocaleString()}</em>}
          </button>
        ))}
      </nav>
      <div className="sidebar-recents">
        <div className="sidebar-section-label">{t("RECENT PACKS")}</div>
        <nav aria-label={t("Recent packs")}>
          {w.packs.slice(0, 6).map((pack) => (
            <button
              key={pack.id}
              className={`nav-item pack-nav-item ${w.pack === pack.id ? "selected" : ""}`}
              onClick={() => openPack(pack.id)}
              title={pack.name}
            >
              <PackArt small color={pack.color} coverAssetId={pack.coverAssetId} />
              <span>{pack.name}</span>
            </button>
          ))}
        </nav>
      </div>
      <div className="sidebar-footer">
        <div className="library-connection">
          <span className={`connection-icon ${w.connection}`}>
            {w.connection === "unavailable" ? <CircleAlert size={16} /> : <Cloud size={16} />}
          </span>
          <div>
            <strong>
              {t(
                w.connection === "online"
                  ? "Library connected"
                  : w.connection === "unavailable"
                    ? "Cloud library unavailable"
                    : w.connection === "offline"
                      ? "Available offline"
                      : "Local library",
              )}
            </strong>
            <small>
              {bytes(w.stats.vaultBytes)} {t("on this device")}
            </small>
          </div>
        </div>
        <nav aria-label={t("Workspace settings")}>
          {w.session.role === "owner" && (
          <button
            className="nav-item"
            title={t("Open Admin Web")}
            onClick={() => void openAdminWeb().catch((error) => w.notify(String(error), true))}
          >
            <ShieldCheck size={19} />
            <span>{t("Admin Web")}</span>
            <ExternalLink size={14} aria-hidden />
          </button>
          )}
          <button
            className={`nav-item ${w.page === "settings" ? "selected" : ""}`}
            title={t("Settings")}
            onClick={() => navigate("settings")}
          >
            <NavLed active={w.page === "settings"} id="nav" />
            <Settings2 size={19} />
            <span>{t("Settings")}</span>
          </button>
        </nav>
        <button
          className="profile"
          onClick={() =>
            w.session.authenticated ? navigate("settings") : signIn()
          }
          aria-label={t(w.session.authenticated ? "Account" : "Sign in")}
        >
          <Avatar name={w.session.name} email={w.session.email} picture={w.session.picture} />
          <span>
            <strong>
              {w.session.name || w.session.email?.split("@")[0] || t("Your workspace")}
            </strong>
            <small>
              {w.session.isOwner ? <ShinyText>{t("Owner account")}</ShinyText> : t(
                w.session.authenticated
                  ? w.session.isOwner
                    ? "Owner account"
                    : w.session.accessStatus === "pending"
                      ? "Awaiting approval"
                      : "Customer account"
                  : "Sign in",
              )}
            </small>
          </span>
        </button>
      </div>
    </div>
  );
}
function notificationBody(body: string) {
  const added = /^(\d+) sounds added to your library$/.exec(body);
  if (added) return `${Number(added[1]).toLocaleString()} ${t("sounds added to your library")}`;
  const sounds = /^(\d+) sounds$/.exec(body);
  return sounds ? `${Number(sounds[1]).toLocaleString()} ${t("sounds")}` : body;
}
