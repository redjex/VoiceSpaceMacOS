import { convertFileSrc } from "@tauri-apps/api/core";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { confirm, open, save } from "@tauri-apps/plugin-dialog";
import { useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { api, type Entry, type Job, type Permissions } from "./api";
import { day, duration, megabytes, t, time } from "./i18n";
import { useApp } from "./state";
import { hotkeyFrom, shortcutLabel } from "./shortcuts";
import { ACCENTS, TEXT_SCALE, toneBackground } from "./theme";
import { Bubbles, Button, Icon, Meter, plainText, Progress, Row, Segmented, Switch, transcriptText } from "./ui";

const AUDIO = ["mp3", "wav", "m4a", "aac", "ogg", "oga", "opus", "flac", "mp4", "mkv", "webm", "mov", "wma", "aiff", "caf"];
const words = (text: string) => (text.trim() ? text.trim().split(/\s+/).length : 0);

function ModelsGuard({ children }: { children: ReactNode }) {
  const { models, go } = useApp();
  if (models.ready) return <>{children}</>;
  return (
    <div className="empty">
      <span className="row-icon big"><Icon name="download" size={30} /></span>
      <h2>{t("modelsNeededTitle")}</h2>
      <p>{t("modelsNeededText", { size: megabytes(models.totalBytes) })}</p>
      <Button size="large" onClick={() => go("models")}>{t("openModels")}</Button>
    </div>
  );
}

function useCopy() {
  const { toast, fail } = useApp();
  return (text: string) => api.copyText(text).then(() => toast(t("copied"))).catch(fail);
}

export function Dictation() {
  const { session, level, live, done, settings, update, recordings, fail } = useApp();
  const copy = useCopy();
  const mine = session.mode === "dictation" && session.state !== "idle";
  const busy = session.state !== "idle" && !mine;
  const finished = !mine && done?.mode === "dictation" ? done : null;
  const text = mine ? plainText(live?.segments ?? []) : finished?.text ?? "";
  const recent = recordings.filter((r) => r.kind === "dictation" && r.segments.length).slice(0, 12);
  const toggle = () => (session.state === "recording" ? api.sessionStop() : api.sessionStart("dictation", false)).catch(fail);
  return (
    <div className="page narrow">
      <header className="page-head">
        <h1>{t("dictation")}</h1>
        <span className="chip"><Icon name="keyboard" size={16} />{shortcutLabel(settings.hotkey) || t("hotkeyOff")}</span>
      </header>
      <ModelsGuard>
        <section className={`card dictation ${mine ? "live" : ""}`}>
          <div className="dictation-status">
            <Meter level={level.level} active={mine && session.state === "recording"} />
            <span>{mine ? (session.state === "recording" ? `${t("listening")} ${duration(level.elapsedMs)}` : t("processing")) : finished ? (finished.text ? (finished.pasted ? t("pasted") : settings.autoInsert ? t("clipboard") : t("stage_done")) : t("noSpeech")) : t("dictationHint", { hotkey: shortcutLabel(settings.hotkey) || "—" })}</span>
            {text && <Button variant="ghost" size="small" icon="copy" onClick={() => copy(text)}>{t("copy")}</Button>}
          </div>
          <div className={`dictation-text ${text ? "" : "placeholder"}`}>{text || t("dictationEmpty")}</div>
          <div className="dictation-foot">
            <small>{t("words", { count: words(text) })}</small>
            <Button size="large" icon={session.state === "recording" && mine ? "stop" : "mic"} disabled={busy || (mine && session.state === "processing")} onClick={toggle}>
              {mine ? (session.state === "recording" ? t("stopDictation") : t("processing")) : t("startDictation")}
            </Button>
          </div>
        </section>
        <section className="card">
          <Row icon="keyboard" title={t("autoInsert")} sub={t("autoInsertSub")} right={<Switch label={t("autoInsert")} checked={settings.autoInsert} onChange={(autoInsert) => update({ autoInsert })} />} />
        </section>
        {recent.length > 0 && (
          <>
            <h3 className="section">{t("recent")}</h3>
            <section className="card list">
              {recent.map((entry) => (
                <div className="row" key={entry.id}>
                  <span className="row-text"><b className="clamp">{plainText(entry.segments)}</b><small>{day(entry.createdAt)}, {time(entry.createdAt)}</small></span>
                  <Button variant="ghost" size="small" icon="copy" aria-label={t("copy")} onClick={() => copy(plainText(entry.segments))} />
                </div>
              ))}
            </section>
          </>
        )}
      </ModelsGuard>
    </div>
  );
}

export function Chat() {
  const { session, level, live, done, clearDone, settings, update, fail, go } = useApp();
  const mine = session.mode === "chat" && session.state !== "idle";
  const busy = session.state !== "idle" && !mine;
  const finished = !mine && done?.mode === "chat" ? done : null;
  const segments = mine ? live?.segments ?? [] : finished ? finished.entry?.segments ?? live?.segments ?? [] : [];
  const failed = (mine || finished) && live?.speakerFailed;
  return (
    <div className="page chat">
      <header className="page-head">
        <h1>{t("chat")}</h1>
        <label className="chip toggle" title={t("speakersToggleSub")}>
          <Icon name="users" size={16} />{t("speakersToggle")}
          <Switch label={t("speakersToggle")} checked={mine ? session.speakers : settings.speakers} disabled={session.state !== "idle"} onChange={(speakers) => update({ speakers })} />
        </label>
      </header>
      <ModelsGuard>
        <div className="chat-scroll">
          {segments.length === 0 && !mine ? (
            <div className="empty">
              <p>{finished ? t("noSpeech") : t("chatEmpty")}</p>
            </div>
          ) : (
            <Bubbles segments={segments} pending={mine} stick />
          )}
        </div>
        <footer className="chat-foot">
          {failed && <small className="warn">{t("speakerFailed")}</small>}
          {finished?.entry && <small>{t("savedToLibrary")} · <button className="link" onClick={() => go("library", finished.entry!.id)}>{t("open")}</button></small>}
          <div className="chat-actions">
            {mine && <span className="timer"><Meter level={level.level} active={session.state === "recording"} />{duration(level.elapsedMs)}</span>}
            {mine && session.state === "recording" && <Button variant="surface" size="large" onClick={() => api.sessionCancel()}>{t("cancel")}</Button>}
            {finished && <Button variant="surface" size="large" icon="plus" onClick={clearDone}>{t("newChat")}</Button>}
            <Button size="large" className="wide" icon={mine ? "stop" : "mic"} disabled={busy || (mine && session.state === "processing")}
              onClick={() => (mine ? api.sessionStop() : api.sessionStart("chat", settings.speakers)).catch(fail)}>
              {mine ? (session.state === "recording" ? t("stopRecording") : t("processing")) : t("startRecording")}
            </Button>
          </div>
        </footer>
      </ModelsGuard>
    </div>
  );
}

function JobCard({ job }: { job: Job }) {
  const { go, dismissJob } = useApp();
  const active = !["done", "error", "cancelled"].includes(job.stage);
  const preview = job.transcript?.segments.slice(-2).map((s) => s.text).join(" ");
  return (
    <section className="card job">
      <div className="row">
        <span className="row-icon"><Icon name={job.stage === "done" ? "check" : job.stage === "error" ? "x" : "file"} size={22} /></span>
        <span className="row-text">
          <b className="clamp1">{job.title || t("audioFiles")}</b>
          <small>{job.stage === "error" ? job.error : t(`stage_${job.stage}`)}{active && job.stage !== "waiting" ? ` · ${job.percent}%` : ""}</small>
        </span>
        {active && <Button variant="surface" size="small" onClick={() => api.jobCancel(job.id)}>{t("cancel")}</Button>}
        {job.stage === "done" && <Button size="small" onClick={() => go("library", job.id)}>{t("open")}</Button>}
        {!active && <Button variant="ghost" size="small" icon="x" aria-label={t("cancel")} onClick={() => dismissJob(job.id)} />}
      </div>
      {active && <Progress value={job.stage === "waiting" ? 0 : job.percent} />}
      {active && preview && <p className="preview">{preview}</p>}
    </section>
  );
}

export function Import() {
  const { settings, jobs, fail, recordings } = useApp();
  const [speakers, setSpeakers] = useState(settings.speakers);
  const [over, setOver] = useState(false);
  const start = (path: string) => api.importStart(path, speakers).catch(fail);
  useEffect(() => {
    const subscription = getCurrentWebview().onDragDropEvent((event) => {
      if (event.payload.type === "over" || event.payload.type === "enter") setOver(true);
      else setOver(false);
      if (event.payload.type === "drop") event.payload.paths.forEach((path) => api.importStart(path, speakers).catch(fail));
    });
    return () => { subscription.then((off) => off()); };
  }, [speakers, fail]);
  const choose = async () => {
    const picked = await open({ multiple: true, filters: [{ name: t("audioFiles"), extensions: AUDIO }] });
    for (const path of picked ?? []) await start(path);
  };
  const imports = jobs.filter((j) => !recordings.some((r) => r.id === j.id && r.kind !== "import"));
  return (
    <div className="page narrow">
      <header className="page-head">
        <h1>{t("importTitle")}</h1>
        <label className="chip toggle" title={t("speakersToggleSub")}>
          <Icon name="users" size={16} />{t("speakersToggle")}
          <Switch label={t("speakersToggle")} checked={speakers} onChange={setSpeakers} />
        </label>
      </header>
      <ModelsGuard>
        <section className={`card drop ${over ? "over" : ""}`}>
          <span className="row-icon big"><Icon name="upload" size={30} /></span>
          <h2>{t("importDrop")}</h2>
          <p>{t("importHint")}</p>
          <Button size="large" icon="folder" onClick={choose}>{t("importChoose")}</Button>
        </section>
        {imports.map((job) => <JobCard key={job.id} job={job} />)}
      </ModelsGuard>
    </div>
  );
}

function entryTitle(entry: Entry) { return entry.title || t(`kind_${entry.kind}`); }

function entryState(entry: Entry) {
  if (entry.status === "no_speech") return t("noSpeech");
  if (entry.status === "saved" || entry.status === "processing") return t("notTranscribed");
  return entry.speakerCount > 0 ? t("speakersCount", { count: entry.speakerCount }) : "";
}

function Detail({ entry }: { entry: Entry }) {
  const { jobs, reload, fail, toast, models, go } = useApp();
  const copy = useCopy();
  const [audio, setAudio] = useState("");
  const [title, setTitle] = useState<string | null>(null);
  useEffect(() => {
    setAudio(""); setTitle(null);
    api.recordingAudio(entry.id).then((path) => setAudio(convertFileSrc(path))).catch(() => {});
  }, [entry.id]);
  const job = jobs.find((j) => j.id === entry.id && !["done", "error", "cancelled"].includes(j.stage));
  const segments = job?.transcript?.segments ?? entry.segments;
  const text = transcriptText(segments);
  const rename = async () => {
    if (title !== null && title.trim() !== entry.title) await api.renameRecording(entry.id, title).then(reload).catch(fail);
    setTitle(null);
  };
  const exportText = async () => {
    const path = await save({ defaultPath: `${entryTitle(entry).replace(/[\\/:*?"<>|…]/g, "").trim() || "VoiceSpace"}.txt`, filters: [{ name: "Text", extensions: ["txt"] }] });
    if (path) api.exportText(path, text).then(() => toast(t("stage_done"))).catch(fail);
  };
  const remove = async () => {
    if (await confirm(t("deleteConfirm"), { title: "VoiceSpace", kind: "warning" })) api.deleteRecording(entry.id).then(reload).catch(fail);
  };
  const again = (speakers: boolean) => (models.ready ? api.retranscribe(entry.id, speakers).catch(fail) : go("models"));
  return (
    <div className="detail">
      <header>
        {title === null ? (
          <h2 onDoubleClick={() => setTitle(entry.title)}>{entryTitle(entry)} <button className="link icon" aria-label={t("rename")} onClick={() => setTitle(entry.title)}><Icon name="pencil" size={16} /></button></h2>
        ) : (
          <input autoFocus className="title-input" value={title} onChange={(e) => setTitle(e.target.value)} onBlur={rename} onKeyDown={(e) => { if (e.key === "Enter") rename(); if (e.key === "Escape") setTitle(null); }} />
        )}
        <small>{t(`kind_${entry.kind}`)} · {day(entry.createdAt)}, {time(entry.createdAt)} · {duration(entry.durationMs)}{entryState(entry) ? ` · ${entryState(entry)}` : ""}</small>
      </header>
      {audio && <audio controls src={audio} preload="metadata" />}
      <div className="detail-actions">
        <Button variant="surface" size="small" icon="copy" disabled={!text} onClick={() => copy(text)}>{t("copy")}</Button>
        <Button variant="surface" size="small" icon="file" disabled={!text} onClick={exportText}>{t("export")}</Button>
        <Button variant="surface" size="small" icon="refresh" disabled={!!job} onClick={() => again(false)}>{t("retranscribe")}</Button>
        <Button variant="surface" size="small" icon="users" disabled={!!job} onClick={() => again(true)}>{t("withSpeakers")}</Button>
        <Button variant="danger" size="small" icon="trash" disabled={!!job} onClick={remove}>{t("delete")}</Button>
      </div>
      {job && (
        <div className="detail-job">
          <small>{t(`stage_${job.stage}`)}{job.stage !== "waiting" ? ` · ${job.percent}%` : ""}</small>
          <Progress value={job.percent} />
          <Button variant="ghost" size="small" onClick={() => api.jobCancel(job.id)}>{t("cancel")}</Button>
        </div>
      )}
      <div className="detail-text">
        {segments.length === 0 ? <p className="muted">{job ? "" : entry.status === "no_speech" ? t("noSpeech") : t("notTranscribed")}</p>
          : entry.kind === "dictation" && !segments.some((s) => s.speaker) ? <p className="plain">{plainText(segments)}</p>
          : <Bubbles segments={segments} pending={!!job && job.stage === "recognizing"} />}
      </div>
    </div>
  );
}

export function Library() {
  const { recordings, selected, go } = useApp();
  const [filter, setFilter] = useState<"all" | Entry["kind"]>("all");
  const shown = useMemo(() => recordings.filter((r) => filter === "all" || r.kind === filter), [recordings, filter]);
  const current = recordings.find((r) => r.id === selected) ?? null;
  if (recordings.length === 0) {
    return (
      <div className="page">
        <header className="page-head"><h1>{t("library")}</h1></header>
        <div className="empty">
          <span className="row-icon big"><Icon name="list" size={30} /></span>
          <h2>{t("libraryEmptyTitle")}</h2>
          <p>{t("libraryEmptyText")}</p>
        </div>
      </div>
    );
  }
  let group = "";
  return (
    <div className="page library">
      <div className="library-list">
        <header className="page-head"><h1>{t("library")}</h1></header>
        <div className="chips">
          {(["all", "chat", "dictation", "import"] as const).map((kind) => (
            <button key={kind} className={`chip ${filter === kind ? "active" : ""}`} onClick={() => setFilter(kind)}>{kind === "all" ? t("all") : t(`kind_${kind}`)}</button>
          ))}
        </div>
        <div className="library-scroll">
          {shown.map((entry) => {
            const label = day(entry.createdAt);
            const heading = label !== group ? <h3 className="section" key={`g-${label}`}>{label}</h3> : null;
            group = label;
            return (
              <div key={entry.id}>
                {heading}
                <button className={`card item ${entry.id === selected ? "active" : ""}`} onClick={() => go("library", entry.id)}>
                  <span className="row-icon"><Icon name={entry.kind === "chat" ? "wave" : entry.kind === "dictation" ? "keyboard" : "file"} size={20} /></span>
                  <span className="row-text">
                    <b className="clamp1">{entryTitle(entry)}</b>
                    <small>{time(entry.createdAt)} · {duration(entry.durationMs)}{entryState(entry) ? ` · ${entryState(entry)}` : ""}</small>
                  </span>
                </button>
              </div>
            );
          })}
        </div>
      </div>
      <div className="library-detail card">
        {current ? <Detail entry={current} key={current.id} /> : <div className="empty"><p>{t("selectRecording")}</p></div>}
      </div>
    </div>
  );
}

export function Models() {
  const { models, modelsProgress, setModelsProgress, fail } = useApp();
  const running = modelsProgress?.state === "running";
  const [importing, setImporting] = useState(false);
  useEffect(() => { if (!running) setImporting(false); }, [running]);
  const download = () => { setModelsProgress(null); api.modelsDownload().catch(fail); };
  const folder = async () => {
    const picked = await open({ directory: true });
    if (!picked) return;
    setModelsProgress(null); setImporting(true);
    api.modelsImport(picked).catch(fail);
  };
  const percent = running ? (modelsProgress.completed / modelsProgress.total) * 100 : 0;
  return (
    <div className="page narrow">
      <header className="page-head"><h1>{t("modelsTitle")}</h1></header>
      <section className="card pad">
        <Row icon={models.ready ? "check" : "download"} title={models.ready ? t("modelsReady") : t("modelsMissing")} sub={t("modelsAbout")} />
        {running && (
          <div className="models-progress">
            <small>{importing ? t("checking") : t("downloading")} · {megabytes(modelsProgress.completed)} / {megabytes(modelsProgress.total)} · {modelsProgress.file}</small>
            <Progress value={percent} />
          </div>
        )}
        {modelsProgress?.state === "error" && <p className="warn">{modelsProgress.error}</p>}
        {!models.ready && (
          <div className="models-actions">
            {running ? <Button variant="surface" size="large" onClick={() => api.modelsCancel()}>{t("cancel")}</Button>
              : <Button size="large" icon="download" onClick={download}>{t(models.remainingBytes < models.totalBytes ? "resume" : "download", { size: megabytes(models.remainingBytes) })}</Button>}
          </div>
        )}
      </section>
      {!models.ready && !running && (
        <section className="card">
          <Row icon="folder" title={t("fromFolder")} sub={t("fromFolderSub")} onClick={folder} />
        </section>
      )}
      <p className="muted small">{t("folder")}: {models.directory}</p>
    </div>
  );
}

export function SettingsPage({ avatar }: { avatar: ReactNode }) {
  const { settings, update, auth, setAuth, version, session, fail } = useApp();
  const [capturing, setCapturing] = useState(false);
  const hotkeyButton = useRef<HTMLButtonElement>(null);
  const captureActions = useRef({ update, fail });
  captureActions.current = { update, fail };
  const [microphones, setMicrophones] = useState<string[]>([]);
  const [permissions, setPermissions] = useState<Permissions | null>(null);
  const [requesting, setRequesting] = useState(false);
  useEffect(() => { api.microphones().then(setMicrophones).catch(() => {}); }, []);
  useEffect(() => {
    let disposed = false;
    const refresh = () => api.permissionsStatus().then((status) => { if (!disposed) setPermissions(status); }).catch(() => {});
    void refresh();
    const timer = window.setInterval(refresh, 1500);
    window.addEventListener("focus", refresh);
    return () => { disposed = true; window.clearInterval(timer); window.removeEventListener("focus", refresh); };
  }, []);
  const requestPermission = async (kind: "microphone" | "accessibility") => {
    setRequesting(true);
    try { await api.privacySettings(kind); setPermissions(await api.permissionsStatus()); }
    catch (error) { fail(error); }
    finally { setRequesting(false); }
  };
  const user = auth?.status === "signedIn" ? auth.user : null;
  const leave = async () => { await api.authLogout().catch(() => {}); setAuth({ status: "signedOut" }); };
  useEffect(() => {
    if (!capturing) return;
    let disposed = false;
    let ready = false;
    let saving = false;
    // Safari does not focus buttons on mouse clicks. Listen at the window level too,
    // so modifier combinations do not depend on the button's default focus behavior.
    hotkeyButton.current?.focus();
    const suspend = api.hotkeyCapture(true).then(() => { ready = !disposed; }).catch((error) => {
      if (!disposed) { captureActions.current.fail(error); setCapturing(false); }
    });
    const cancel = () => setCapturing(false);
    const capture = (event: KeyboardEvent) => {
      event.preventDefault();
      event.stopImmediatePropagation();
      if (event.key === "Escape") { cancel(); return; }
      if (!ready || saving || event.repeat || event.isComposing) return;
      const hotkey = hotkeyFrom(event);
      if (!hotkey) return;
      saving = true;
      void captureActions.current.update({ hotkey }).then((saved) => {
        saving = false;
        if (!disposed && saved) setCapturing(false);
      });
    };
    window.addEventListener("keydown", capture, true);
    window.addEventListener("blur", cancel);
    return () => {
      disposed = true;
      window.removeEventListener("keydown", capture, true);
      window.removeEventListener("blur", cancel);
      void suspend.then(() => api.hotkeyCapture(false)).catch((error) => captureActions.current.fail(error));
    };
  }, [capturing]);
  return (
    <div className="page narrow settings-page">
      <header className="page-head"><h1>{t("settings")}</h1></header>
      <section className="card pad account-card">
        {avatar}
        <span className="row-text"><b>{user?.name}</b><small>{user?.provider === "google" ? "Google" : "Telegram"}{auth?.status === "signedIn" && auth.offline ? ` · ${t("offline")}` : ""}</small></span>
        <Button variant="surface" icon="logout" disabled={session.state !== "idle"} onClick={leave}>{t("signOut")}</Button>
      </section>

      <h3 className="section">{t("dictationSettings")}</h3>
      {permissions?.macos && <section className="card">
        <Row icon="mic" title={t("macMicrophone")} sub={t("macMicrophoneSub")} right={permissions.microphone === "granted" ? <span className="chip">{t("permissionGranted")}</span> : <Button size="small" disabled={requesting} onClick={() => requestPermission("microphone")}>{t("permissionAllow")}</Button>} />
        <hr />
        <Row icon="keyboard" title={t("macAccessibility")} sub={t("macAccessibilitySub")} right={permissions.accessibility ? <span className="chip">{t("permissionGranted")}</span> : <Button size="small" disabled={requesting} onClick={() => requestPermission("accessibility")}>{t("permissionAllow")}</Button>} />
      </section>}
      <section className="card">
        <Row icon="keyboard" title={t("hotkey")} sub={t("hotkeySub")} right={
          <span className="hotkey">
            <button ref={hotkeyButton} type="button" aria-pressed={capturing} disabled={session.state !== "idle"} className={`chip key ${capturing ? "active" : ""}`} onClick={(event) => { event.currentTarget.focus(); setCapturing(true); }} onBlur={() => setCapturing(false)}>
              {capturing ? t("hotkeyPress") : shortcutLabel(settings.hotkey) || t("hotkeyOff")}
            </button>
            {settings.hotkey && <Button variant="ghost" size="small" icon="x" disabled={session.state !== "idle"} aria-label={t("hotkeyClear")} onClick={() => update({ hotkey: "" })} />}
          </span>} />
        <hr />
        <Row icon="copy" title={t("autoInsert")} sub={t("autoInsertSub")} right={<Switch label={t("autoInsert")} checked={settings.autoInsert} onChange={(autoInsert) => update({ autoInsert })} />} />
        <hr />
        <Row icon="users" title={t("speakersToggle")} sub={t("speakersToggleSub")} right={<Switch label={t("speakersToggle")} checked={settings.speakers} onChange={(speakers) => update({ speakers })} />} />
        <hr />
        <Row icon="mic" title={t("microphone")} right={
          <select className="settings-select" aria-label={t("microphone")} value={settings.microphone} onChange={(e) => update({ microphone: e.target.value })}>
            <option value="">{t("microphoneDefault")}</option>
            {microphones.map((name) => <option key={name} value={name}>{name}</option>)}
          </select>} />
      </section>

      <h3 className="section">{t("appearance")}</h3>
      <section className="card">
        <Row title={t("theme")} right={
          <Segmented label={t("theme")} value={settings.light} onChange={(light) => update({ light })} options={[
            { value: false, label: t("themeDark"), icon: "moon" }, { value: true, label: t("themeLight"), icon: "sun" },
          ]} />} />
        <hr />
        <Row title={t("accent")} right={
          <span className="swatches">{ACCENTS.map((color, i) => <button key={color} aria-label={color} className={settings.accent === i ? "active" : ""} style={{ background: color }} onClick={() => update({ accent: i })} />)}</span>} />
        <hr />
        <Row title={t("background")} right={
          <span className="swatches">{[0, 1, 2].map((i) => <button key={i} aria-label={String(i)} className={`tone ${settings.tone === i ? "active" : ""}`} style={{ background: toneBackground(settings.light, i) }} onClick={() => update({ tone: i })} />)}</span>} />
        <hr />
        <Row title={t("textSize")} right={
          <select className="settings-select" aria-label={t("textSize")} value={settings.text} onChange={(e) => update({ text: Number(e.target.value) })}>
            {([0, 1, 2, 3] as const).map((i) => <option key={i} value={i} style={{ fontSize: `${TEXT_SCALE[i]}em` }}>{t(`size${i}`)}</option>)}
          </select>} />
        <hr />
        <Row title={t("animations")} sub={t("animationsSub")} right={<Switch label={t("animations")} checked={settings.animations} onChange={(animations) => update({ animations })} />} />
        <hr />
        <Row title={t("language")} right={
          <Segmented label={t("language")} value={settings.language} onChange={(language) => update({ language })} options={[
            { value: "ru", label: "Русский", lang: "ru" }, { value: "en", label: "English", lang: "en" },
          ]} />} />
      </section>

      <h3 className="section">{t("about")}</h3>
      <section className="card pad">
        <b>VoiceSpace · {t("version", { version })}</b>
        <p className="muted small">{t("legal")}</p>
      </section>
    </div>
  );
}
