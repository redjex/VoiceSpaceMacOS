import { listen } from "@tauri-apps/api/event";
import { useEffect, useRef, useState } from "react";
import { api, type Bootstrap, type Level, type SessionInfo, type Settings } from "./api";
import authBackground from "./assets/auth_background.png";
import googleLogo from "./assets/google_logo.png";
import logo from "./assets/logo.svg";
import worldMap from "./assets/figma_world_map.png";
import { errorText, megabytes, setLanguage, t } from "./i18n";
import { Chat, Dictation, Import, Library, Models, SettingsPage } from "./pages";
import { AppProvider, useApp, type Page } from "./state";
import { shortcutLabel } from "./shortcuts";
import { applyTheme } from "./theme";
import { Button, Icon, Meter, Row } from "./ui";

export function Root() {
  const [boot, setBoot] = useState<Bootstrap | null>(null);
  useEffect(() => { api.bootstrap().then(setBoot); }, []);
  if (!boot) return null;
  return <AppProvider boot={boot}><Gate hotkeyError={boot.hotkeyError} /></AppProvider>;
}

function Gate({ hotkeyError }: { hotkeyError: string | null }) {
  const { auth, setAuth, fail, toast } = useApp();
  useEffect(() => {
    api.authRestore().then(setAuth).catch((error) => { setAuth({ status: "signedOut" }); if (String(error) !== "network_error") fail(error); });
    if (hotkeyError) toast(t("hotkeyBusy", { hotkey: shortcutLabel(hotkeyError) }));
  }, []); // eslint-disable-line react-hooks/exhaustive-deps
  const waiting = auth?.status === "waiting";
  useEffect(() => {
    if (!waiting) return;
    const timer = window.setInterval(() => {
      api.authRestore().then(setAuth).catch((error) => {
        if (String(error) === "network_error" || String(error) === "rate_limited") return;
        setAuth({ status: "signedOut" });
        fail(error);
      });
    }, 2000);
    return () => window.clearInterval(timer);
  }, [waiting, setAuth, fail]);
  if (!auth) return <div className="splash"><img src={logo} alt="" /></div>;
  if (auth.status !== "signedIn") return <Auth />;
  return <Shell />;
}

const COLUMNS = 24, ROWS = 8, PERIOD = 16000, STRIP = 4;

/** The Android entry artwork (ConceptBackgroundView): it starts 188/874 down the window and its columns sway on a 16 s loop. */
export function Wave({ animate }: { animate: boolean }) {
  const canvas = useRef<HTMLCanvasElement>(null);
  useEffect(() => {
    const element = canvas.current!;
    const context = element.getContext("2d")!;
    const image = new Image();
    let frame = 0;
    const draw = (now: number) => {
      const { clientWidth: width, clientHeight: full } = element;
      if (element.width !== width || element.height !== full) { element.width = width; element.height = full; }
      context.clearRect(0, 0, width, full);
      const top = Math.round((full * 188) / 874), height = full - top;
      if (!animate) context.drawImage(image, 0, top, width, height);
      else {
        const t = ((now % PERIOD) / PERIOD) * 2 * Math.PI;
        const rows = image.height / ROWS;
        for (let x = 0; x < width; x += STRIP) {
          const p = ((x + STRIP / 2) / width) * COLUMNS * 0.61;
          const shift = height * 0.026 * (Math.sin(2 * t + p) - Math.sin(p) + 0.4 * (Math.sin(3 * t - p * 1.7) + Math.sin(p * 1.7)));
          const sx = (x / width) * image.width, sw = (STRIP / width) * image.width;
          // Only interior rows move, so the artwork stays pinned to its top and bottom edges.
          const edge = (row: number) => Math.round(top + (height * row) / ROWS + shift * 4 * (row / ROWS) * (1 - row / ROWS));
          for (let row = 0; row < ROWS; row++) context.drawImage(image, sx, row * rows, sw, rows, x, edge(row), STRIP, edge(row + 1) - edge(row));
        }
        frame = requestAnimationFrame(draw);
      }
    };
    const start = () => { cancelAnimationFrame(frame); frame = requestAnimationFrame(draw); };
    image.onload = start;
    image.src = authBackground;
    window.addEventListener("resize", start);
    return () => { cancelAnimationFrame(frame); window.removeEventListener("resize", start); image.onload = null; };
  }, [animate]);
  return <canvas className="auth-wave" ref={canvas} />;
}

/** Plane from the official Telegram logo without its circle, the same drawable as on Android. */
function TelegramPlane() {
  return <svg width="26" height="22" viewBox="185 300 550 455" fill="currentColor" aria-hidden><path d="M226.328419,494.722069 C372.088573,431.216685 469.284839,389.350049 517.917216,369.122161 C656.772535,311.36743 685.625481,301.334815 704.431427,301.003532 C708.567621,300.93067 717.815839,301.955743 723.806446,306.816707 C728.864797,310.92121 730.256552,316.46581 730.922551,320.357329 C731.588551,324.248848 732.417879,333.113828 731.758626,340.040666 C724.234007,419.102486 691.675104,610.964674 675.110982,699.515267 C668.10208,736.984342 654.301336,749.547532 640.940618,750.777006 C611.904684,753.448938 589.856115,731.588035 561.733393,713.153237 C517.726886,684.306416 492.866009,666.349181 450.150074,638.200013 C400.78442,605.66878 432.786119,587.789048 460.919462,558.568563 C468.282091,550.921423 596.21508,434.556479 598.691227,424.000355 C599.00091,422.680135 599.288312,417.758981 596.36474,415.160431 C593.441168,412.561881 589.126229,413.450484 586.012448,414.157198 C581.598758,415.158943 511.297793,461.625274 375.109553,553.556189 C355.154858,567.258623 337.080515,573.934908 320.886524,573.585046 C303.033948,573.199351 268.692754,563.490928 243.163606,555.192408 C211.851067,545.013936 186.964484,539.632504 189.131547,522.346309 C190.260287,513.342589 202.659244,504.134509 226.328419,494.722069 Z" /></svg>;
}

function Auth() {
  const { auth, setAuth, fail, settings } = useApp();
  const [busy, setBusy] = useState(false);
  const waiting = auth?.status === "waiting";
  const begin = async (provider: "google" | "telegram") => {
    setBusy(true);
    try { await api.authBegin(provider); setAuth({ status: "waiting" }); }
    catch (error) { fail(error); }
    setBusy(false);
  };
  const cancel = async () => { setAuth({ status: "signedOut" }); await api.authLogout().catch(() => {}); };
  return (
    <div className="auth">
      <Wave animate={settings.animations} />
      <div className="auth-box">
        <div className="wordmark"><img src={logo} alt="" /> VoiceSpace</div>
        {waiting ? (
          <>
            <h1>{t("waitingBrowser")}</h1>
            <p>{t("waitingBrowserHint")}</p>
            <div className="bubble typing center"><i /><i /><i /></div>
            <Button variant="surface" size="large" onClick={cancel}>{t("cancel")}</Button>
          </>
        ) : (
          <>
            <h1>{t("signUp")}</h1>
            <button className="button white large provider" disabled={busy} onClick={() => begin("google")}><img src={googleLogo} alt="" /><span>Google</span></button>
            <button className="button accent large provider" disabled={busy} onClick={() => begin("telegram")}><TelegramPlane /><span>Telegram</span></button>
            <p>{t("signInHint")}</p>
          </>
        )}
      </div>
    </div>
  );
}

type NavLabel = "home" | "dictation" | "chat" | "import" | "library";
/** Groups are split by space, not by headings: home, the three ways to capture speech, then the results. */
const NAV: { page: Page; icon: string; label: NavLabel }[][] = [
  [{ page: "home", icon: "home", label: "home" }],
  [
    { page: "dictation", icon: "keyboard", label: "dictation" },
    { page: "chat", icon: "wave", label: "chat" },
    { page: "import", icon: "upload", label: "import" },
  ],
  [{ page: "library", icon: "list", label: "library" }],
];

const photos = new Map<string, string>();

function initials(name: string) {
  const words = name.trim().split(/\s+/).filter(Boolean);
  if (!words.length) return "VS";
  return ([...words[0]][0] + (words.length > 1 ? [...words[words.length - 1]][0] : "")).toUpperCase();
}

/** The photo is fetched by the app itself, as on Android; the WebView is only the fallback. Memory only, never on disk. */
function Avatar({ size }: { size: number }) {
  const { auth } = useApp();
  const user = auth?.status === "signedIn" ? auth.user : null;
  const url = user?.avatarUrl ?? "";
  const [photo, setPhoto] = useState(photos.get(url) ?? "");
  const [source, setSource] = useState(url ? "loading" : "none");
  useEffect(() => {
    let current = true;
    setPhoto(photos.get(url) ?? "");
    setSource(url ? (photos.has(url) ? "app" : "loading") : "none");
    if (url && !photos.has(url)) {
      api.avatar(url).then((data) => { photos.set(url, data); if (current) { setPhoto(data); setSource("app"); } })
        .catch((reason) => { if (current) { setPhoto(url); setSource(`webview after ${reason}`); } });
    }
    return () => { current = false; };
  }, [url]);
  const style = { width: size, height: size, fontSize: size * 0.4 };
  if (photo) return <img className="avatar" style={style} src={photo} alt="" referrerPolicy="no-referrer" data-source={source} onError={() => { setPhoto(""); setSource(`failed: ${source}`); }} />;
  return <span className="avatar" style={style} data-source={source}>{initials(user?.name ?? "")}</span>;
}

function Shell() {
  const { page, go, auth, models, modelsProgress, session, level, jobs, recordings } = useApp();
  const user = auth?.status === "signedIn" ? auth.user : null;
  const working = jobs.filter((j) => !["done", "error", "cancelled"].includes(j.stage)).length;
  return (
    <div className="shell">
      <div className={`chat-glow ${page === "chat" ? "on" : ""} ${session.mode === "chat" && session.state === "recording" ? "strong" : ""}`} />
      <aside className="sidebar">
        <div className="wordmark" translate="no"><img src={logo} alt="" width={24} height={24} /><span>VoiceSpace</span></div>
        <nav className="nav" aria-label="VoiceSpace">
          {NAV.map((group, index) => (
            <div className="nav-group" key={index}>
              {group.map((item) => (
                <button key={item.page} className="nav-item" aria-current={page === item.page ? "page" : undefined} title={t(item.label)} onClick={() => go(item.page)}>
                  <Icon name={item.icon} size={20} />
                  <span className="label">{t(item.label)}</span>
                  {session.state !== "idle" && session.mode === item.page && <Meter level={level.level} active={session.state === "recording"} />}
                  {item.page === "import" && working > 0 && <em>{working}</em>}
                  {item.page === "library" && recordings.length > 0 && <small>{recordings.length}</small>}
                </button>
              ))}
            </div>
          ))}
        </nav>
        <div className="nav-group foot">
          <button className="nav-item" aria-current={page === "models" ? "page" : undefined} title={t("models")} onClick={() => go("models")}>
            <Icon name="box" size={20} />
            <span className="label">{t("models")}</span>
            {modelsProgress?.state === "running" ? <small>{Math.floor((modelsProgress.completed / modelsProgress.total) * 100)}%</small> : !models.ready && <i className="dot" aria-label={t("modelsMissing")} />}
          </button>
          <button className="nav-item user" aria-current={page === "settings" ? "page" : undefined} title={t("settings")} onClick={() => go("settings")}>
            <Avatar size={28} />
            <span className="label">{user?.name}</span>
            <Icon name="settings" size={18} />
          </button>
        </div>
      </aside>
      <main className="content" key={page}>
        {page === "home" && <Home />}
        {page === "dictation" && <Dictation />}
        {page === "chat" && <Chat />}
        {page === "import" && <Import />}
        {page === "library" && <Library />}
        {page === "models" && <Models />}
        {page === "settings" && <SettingsPage avatar={<Avatar size={56} />} />}
      </main>
    </div>
  );
}

function Home() {
  const { go, models, settings } = useApp();
  const [sheet, setSheet] = useState<"privacy" | "faq" | null>(null);
  return (
    <div className="page home">
      <section className="hero card">
        <div className="hero-art"><img src={worldMap} alt="" /></div>
        <div className="hero-body">
          <h1>{t("heroTitle")}</h1>
          <p>{t("heroText")}</p>
          <Button size="large" onClick={() => go(models.ready ? "chat" : "models")}>{t("try")}</Button>
        </div>
      </section>
      {!models.ready && (
        <section className="card notice">
          <Row icon="download" title={t("modelsNeededTitle")} sub={t("modelsNeededText", { size: megabytes(models.totalBytes) })} onClick={() => go("models")} />
        </section>
      )}
      <div className="grid3">
        <button className="card tile" onClick={() => go("dictation")}>
          <span className="row-icon"><Icon name="keyboard" size={22} /></span>
          <b>{t("dictationCardTitle")}</b>
          <small>{t("dictationCardText", { hotkey: shortcutLabel(settings.hotkey) || "—" })}</small>
        </button>
        <button className="card tile" onClick={() => go("chat")}>
          <span className="row-icon"><Icon name="users" size={22} /></span>
          <b>{t("chatCardTitle")}</b>
          <small>{t("chatCardText")}</small>
        </button>
        <button className="card tile" onClick={() => go("import")}>
          <span className="row-icon"><Icon name="upload" size={22} /></span>
          <b>{t("importCardTitle")}</b>
          <small>{t("importCardText")}</small>
        </button>
      </div>
      <section className="card">
        <Row icon="shield" title={t("privacy")} sub={sheet === "privacy" ? t("privacyText") : undefined} onClick={() => setSheet(sheet === "privacy" ? null : "privacy")} />
        <hr />
        <Row icon="help" title={t("faq")} sub={sheet === "faq" ? <span className="pre">{t("faqText")}</span> : undefined} onClick={() => setSheet(sheet === "faq" ? null : "faq")} />
      </section>
    </div>
  );
}

/** Small always-on-top pill shown while dictating into another window. */
export function Overlay() {
  const [session, setSession] = useState<SessionInfo | null>(null);
  const [level, setLevel] = useState(0);
  useEffect(() => {
    document.documentElement.classList.add("overlay-window");
    const use = (settings: Settings) => { setLanguage(settings.language); applyTheme({ ...settings, text: 1 }); };
    api.bootstrap().then((boot) => { use(boot.settings); setSession(boot.session); });
    const subscriptions = [
      listen<Settings>("settings", (e) => use(e.payload)),
      listen<SessionInfo>("session", (e) => setSession(e.payload)),
      listen<Level>("session-level", (e) => setLevel(e.payload.level)),
    ];
    return () => { subscriptions.forEach((s) => s.then((off) => off())); };
  }, []);
  if (!session) return null;
  const recording = session.state === "recording";
  const overlayError = session.error === "accessibility_permission" ? t("overlayAccessibility")
    : session.error === "microphone_permission" ? t("overlayMicrophone") : session.error ? t("overlayError") : "";
  return (
    <div className={`overlay ${session.error ? "failed" : ""}`}>
      {session.error ? <Icon name="x" size={18} /> : <Meter level={level} active={recording} />}
      <span title={session.error ? errorText(session.error) : undefined}>{session.error ? overlayError : recording ? t("listening") : t("processing")}</span>
    </div>
  );
}
