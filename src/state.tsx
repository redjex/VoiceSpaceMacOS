import { listen } from "@tauri-apps/api/event";
import { createContext, useCallback, useContext, useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { api, type AuthState, type Bootstrap, type Done, type Entry, type Job, type Level, type ModelsEvent, type ModelStatus, type SessionInfo, type Settings, type Transcript } from "./api";
import { errorText, setLanguage } from "./i18n";
import { applyTheme } from "./theme";

export type Page = "home" | "dictation" | "chat" | "import" | "library" | "models" | "settings";

interface App {
  version: string;
  settings: Settings;
  update: (change: Partial<Settings>) => Promise<boolean>;
  auth: AuthState | null;
  setAuth: (auth: AuthState) => void;
  models: ModelStatus;
  modelsProgress: ModelsEvent | null;
  setModelsProgress: (event: ModelsEvent | null) => void;
  session: SessionInfo;
  level: Level;
  live: Transcript | null;
  done: Done | null;
  clearDone: () => void;
  jobs: Job[];
  dismissJob: (id: string) => void;
  recordings: Entry[];
  reload: () => void;
  page: Page;
  selected: string | null;
  go: (page: Page, selected?: string) => void;
  toast: (message: string) => void;
  fail: (error: unknown) => void;
}

const Context = createContext<App | null>(null);
export const useApp = () => useContext(Context)!;

const idle: SessionInfo = { state: "idle", mode: "", speakers: false, fromHotkey: false, error: null };

export function AppProvider({ boot, children }: { boot: Bootstrap; children: ReactNode }) {
  const [settings, setSettings] = useState(boot.settings);
  const [auth, setAuthState] = useState<AuthState | null>(null);
  const [models, setModels] = useState(boot.models);
  const [modelsProgress, setModelsProgress] = useState<ModelsEvent | null>(null);
  const [session, setSession] = useState(boot.session ?? idle);
  const [level, setLevel] = useState<Level>({ level: 0, elapsedMs: 0 });
  const [live, setLive] = useState<Transcript | null>(null);
  const [done, setDone] = useState<Done | null>(null);
  const [jobs, setJobs] = useState<Job[]>([]);
  const [recordings, setRecordings] = useState<Entry[]>([]);
  const [page, setPage] = useState<Page>("home");
  const [selected, setSelected] = useState<string | null>(null);
  const [message, setMessage] = useState<{ text: string; id: number } | null>(null);
  const timer = useRef(0);

  setLanguage(settings.language);
  useEffect(() => applyTheme(settings), [settings]);

  const toast = useCallback((text: string) => {
    setMessage({ text, id: Date.now() });
    window.clearTimeout(timer.current);
    timer.current = window.setTimeout(() => setMessage(null), 3200);
  }, []);
  const fail = useCallback((error: unknown) => toast(errorText(error)), [toast]);
  const reload = useCallback(() => { api.recordings().then(setRecordings).catch(() => setRecordings([])); }, []);

  const signedIn = auth?.status === "signedIn";
  const owner = auth?.status === "signedIn" ? auth.user.id : "";
  useEffect(() => { if (signedIn) reload(); else setRecordings([]); }, [signedIn, owner, reload]);

  useEffect(() => {
    const subscriptions = [
      listen<Settings>("settings", (e) => setSettings(e.payload)),
      listen<ModelsEvent>("models", (e) => {
        if (e.payload.status) setModels(e.payload.status);
        setModelsProgress(e.payload.state === "running" || e.payload.state === "error" ? e.payload : null);
      }),
      listen<SessionInfo>("session", (e) => {
        setSession(e.payload);
        if (e.payload.state === "recording") { setLive(null); setDone(null); setLevel({ level: 0, elapsedMs: 0 }); }
        if (e.payload.error) fail(e.payload.error);
      }),
      listen<Level>("session-level", (e) => setLevel(e.payload)),
      listen<Transcript>("session-update", (e) => setLive(e.payload)),
      listen<Done>("session-done", (e) => { setDone(e.payload); reload(); }),
      listen<Job>("job", (e) => {
        setJobs((list) => (list.some((j) => j.id === e.payload.id) ? list.map((j) => (j.id === e.payload.id ? { ...e.payload, transcript: e.payload.transcript ?? j.transcript } : j)) : [e.payload, ...list]));
        if (e.payload.stage === "done" || e.payload.stage === "cancelled") reload();
      }),
    ];
    return () => { subscriptions.forEach((s) => s.then((off) => off())); };
  }, [fail, reload]);

  const update = useCallback(async (change: Partial<Settings>) => {
    const next = { ...settings, ...change };
    setSettings(next);
    try { await api.setSettings(next); return true; }
    catch (error) { setSettings(settings); fail(error); return false; }
  }, [settings, fail]);

  const value = useMemo<App>(() => ({
    version: boot.version, settings, update, auth, setAuth: setAuthState, models, modelsProgress, setModelsProgress, session, level, live, done,
    clearDone: () => { setDone(null); setLive(null); },
    jobs, dismissJob: (id) => setJobs((list) => list.filter((j) => j.id !== id)),
    recordings, reload, page, selected,
    go: (next, id) => { setPage(next); if (id !== undefined) setSelected(id); },
    toast, fail,
  }), [boot.version, settings, update, auth, models, modelsProgress, session, level, live, done, jobs, recordings, reload, page, selected, toast, fail]);

  return (
    <Context.Provider value={value}>
      {children}
      {message && <div className="toast" key={message.id}>{message.text}</div>}
    </Context.Provider>
  );
}
