import { useEffect, useRef, useState, type CSSProperties } from "react";
import { Glyph, type GlyphName } from "./Glyph";
import { Icon, PreviewContext } from "./ui";
import { ShortcutDialog } from "./ShortcutDialog";
import type { ShortcutEdit } from "./userShortcuts";
import { WheelStudio, SceneIcon } from "./WheelStudio";
import { useColumns, WidthField } from "./Columns";
import { AccountWorkspace } from "./AccountWorkspace";
import { accountRequest, type AccountStatus } from "./account";
import { connectedDocument, DesktopEditor, type Document as WheelDocument } from "./DesktopEditor";
import { parseDesktopFile } from "./desktopFile";
import { AppearancePanel } from "./AppearancePanel";
import { GestureLab } from "./GestureLab";
import { DesktopBindings } from "./DesktopBindings";
import { TriggerPage } from "./TriggerPage";
import { ExcludedApplications } from "./ExcludedApplications";
import { accents, defaults, decode, encode, readStudio, restoreStep, sliders, slot, storageKey, validProcess,
  type Scene, type Studio, type SavedLook } from "./wheelModel";
import { wheelDraft } from "./wheelExport";
import { readPreview } from "./readPreview";
import type { Preview } from "./data";
import "./workbench.css";
import "./appearance.css";
import "./shortcut.css";

const nav = [
  ["wheels", "本机轮盘", "wheel"],
  ["triggers", "触发器", "keyboard"],
  ["blacklist", "黑名单", "shield"],
  ["account", "账号与同步", "cloud"],
  ["wheel", "轮盘草稿", "grid"],
  ["gesture", "手势练习", "gesture"],
] as const;
type Page = typeof nav[number][0];
type Panel = "look" | "files" | "new" | "edit" | ShortcutEdit | null;
function currentPage(): Page | "start" {
  const page = new URLSearchParams(location.search).get("page");
  return nav.find(([id]) => id === page)?.[0] ?? "start";
}
function download(name: string, text: string) {
  const a = document.createElement("a");
  a.download = name;
  a.href = URL.createObjectURL(new Blob([text], { type: "application/json" }));
  a.click();
  setTimeout(() => URL.revokeObjectURL(a.href), 5000);
}

export function Workbench({ initial }: { initial: Preview }) {
  const [page, setPage] = useState(currentPage);
  const [account, setAccount] = useState<AccountStatus | null>(null);
  const [desktop, openDesktop] = useState<WheelDocument | null>(null);
  const [accountRefresh, refreshAccount] = useState(0);
  const [wheelError, setWheelError] = useState("");
  const accountKey = account?.state === "enabled" ? account.accountKey : "";
  const accountName = account?.state === "enabled" ? account.name : "";
  const [preview, setPreview] = useState(initial);
  const [examples, showExamples] = useState(false);
  const [sampleList, setSampleList] = useState(false);
  const [source, setSource] = useState("示例触发器");
  const [data, setData] = useState(readStudio);
  const [panel, open] = useState<Panel>(null);
  const [trial, test] = useState(false);
  const [mobileNav, menu] = useState(false);
  const [status, message] = useState("");
  const [saved, setSaved] = useState(true);
  const [comparing, compare] = useState<SavedLook | null>(null);
  const [past, setPast] = useState<Studio[]>([]);
  const [future, setFuture] = useState<Studio[]>([]);
  const timer = useRef(0);
  const coalesce = useRef({ key: "", at: 0 });
  const { scenes, look, shortcuts = [] } = data;
  const scene = scenes.find(s => s.id === data.current)!;
  const wheel = page === "wheel";
  // 对比只影响渲染，不进入当前方案、浏览器存储和撤销记录。
  const display = comparing?.look ?? look;
  const columns = useColumns(display, wheel && !trial && !comparing && (!panel || panel === "look"),
    (next, group) => update({...data, look:next}, group));
  const palette = display.dark ? initial.tokens.dark : initial.tokens.light;
  const accent = accents[display.accent][display.dark ? 2 : 1];
  const vars = Object.fromEntries(Object.entries(palette).map(([key, value]) => ["--" + key, value]));
  const style = {
    "--rail": wheel && columns.rail ? columns.rail.width + "px" : undefined,
    "--panel": wheel && columns.panel ? columns.panel.width + "px" : undefined,
    ...vars, "--ACCENT": accent, "--density": display.density / 100,
    "--ACCENT_BG": "color-mix(in srgb, var(--ACCENT) 10%, var(--INSPECTOR))",
    "--SELECTED": "var(--ACCENT_BG)",
    "--mono-font": '"' + initial.tokens.mono_font + '", monospace',
    colorScheme: display.dark ? "dark" : "light",
  } as CSSProperties;
  const previewOnly = wheel || page === "gesture" || (page === "triggers" && examples) || (page === "blacklist" && sampleList);
  const title = nav.find(([id]) => id === page)?.[1] ?? "正在连接本机 Reflex";

  function notify(text: string) {
    clearTimeout(timer.current);
    message(text);
    timer.current = window.setTimeout(() => message(""), 2600);
  }
  function update(next: Studio, group = "") {
    const now = Date.now();
    if (!group || coalesce.current.key !== group || now - coalesce.current.at > 700) {
      setPast(list => [...list.slice(-49), data]);
    }
    coalesce.current = {key: group, at: now};
    setData(next); setFuture([]);
  }
  function travel(redo: boolean) {
    const stack = redo ? future : past;
    const item = stack.at(-1);
    if (!item) return false;
    const next = restoreStep(data, item, wheel && !trial);
    if (!next) return false;
    (redo ? setFuture : setPast)(stack.slice(0, -1));
    (redo ? setPast : setFuture)(list => [...list, data]);
    coalesce.current.key = "";
    message("");
    setData(next);
    return true;
  }
  function canLeave() {
    if (document.querySelector('.desktop-editor[aria-busy="true"],[data-account-saving="true"]')) return false;
    return !document.querySelector('[data-account-unsaved="true"]') ||
      window.confirm("配置修改还没保存，确认放弃并离开？");
  }
  function go(next: Page, app?: string) {
    if (next !== page && !canLeave()) return;
    message("");
    if (app) setData(current => ({ ...current, current: app }));
    if (next !== page) {
      openDesktop(null);
      setWheelError("");
      if (next === "blacklist") setSampleList(false);
      if (next === "triggers") showExamples(false);
      const url = new URL(location.href);
      url.searchParams.set("page", next);
      history.pushState(null, "", url);
    }
    menu(false); test(false); open(null); setPage(next);
  }
  function changeScene(next: Scene) {
    const same = scene.slots.every((item, i) => item.id === next.slots[i].id);
    const changed = scene.slots.findIndex((item, i) => item.label !== next.slots[i].label);
    update({ ...data, scenes: scenes.map(s => s.id === next.id ? next : s) },
      same && changed >= 0 ? next.id + "-label-" + changed : "");
  }
  useEffect(() => {
    try { localStorage.setItem(storageKey, encode(data)); setSaved(true); }
    catch { setSaved(false); }
  }, [data]);
  useEffect(() => {
    const back = () => {
      const target = currentPage();
      const remembered = history.state?.reflexHome;
      const next = target === "start" && (remembered === "wheel" || remembered === "wheels") ? remembered : target;
      if (next !== page && ((desktop && !desktop.accountKey) || !canLeave())) {
        const url = new URL(location.href);
        url.searchParams.set("page", page);
        history.pushState(null, "", url);
        return;
      }
      if (next !== page) {
        openDesktop(null); setWheelError(""); setSampleList(false); showExamples(false);
      }
      setPage(next); menu(false); open(null); test(false);
    };
    window.addEventListener("popstate", back);
    return () => window.removeEventListener("popstate", back);
  }, [desktop, page]);
  useEffect(() => () => clearTimeout(timer.current), []);
  useEffect(() => {
    const key = (e: KeyboardEvent) => {
      if (desktop || (panel && typeof panel === "object")) return;
      const undo = (e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "z";
      if ((comparing || columns.dragging) && (e.key === "Escape" || undo)) {
        e.preventDefault(); compare(null); columns.cancel(); return;
      }
      if (e.key === "Escape") { menu(false); open(null); }
      if (undo && (panel === "look" || (wheel && !trial && !panel))
        && !(e.target instanceof HTMLElement && e.target.matches("input,textarea,select,[contenteditable]"))) {
        if (travel(e.shiftKey)) e.preventDefault();
      }
    };
    window.addEventListener("keydown", key);
    return () => window.removeEventListener("keydown", key);
  });
  useEffect(() => { document.title = (desktop && !desktop.accountKey ? "轮盘副本" : title) + " · Reflex"; }, [desktop, title]);
  useEffect(() => {
    if (page !== "start" && page !== "wheels" && page !== "account"
      && (page !== "triggers" || examples) && (page !== "blacklist" || sampleList)) {
      setAccount(null);
      return;
    }
    let alive = true, timeout = 0;
    // 首页刷新重新按登录状态选择，后退则回到原始数据源。
    function openHome(source: "wheel" | "wheels") {
      if (page !== "start") return;
      history.replaceState({ ...history.state, reflexHome: source }, "");
      setPage(source);
    }
    async function check() {
      try {
        const next = await accountRequest({op:"status"}) as AccountStatus;
        if (!alive) return;
        setAccount(next);
        // 只在第一次打开首页时选择数据源。连接状态随后变化也不能把草稿切到日常配置。
        openHome(next.state === "enabled" ? "wheels" : "wheel");
        if (desktop?.accountKey && (next.state !== "enabled" || next.accountKey !== desktop.accountKey)) {
          openDesktop(null);
          setWheelError("设备账号已改变，请重新打开本机轮盘。");
        }
      } catch (err) {
        if (!alive) return;
        openHome("wheel");
        const error = err instanceof Error ? err.message : "暂时无法连接本机账号。";
        setAccount(previous => previous?.state === "enabled" ? previous : {state:"unavailable",error});
      }
      if (alive) timeout = window.setTimeout(check, document.hidden ? 30000 : 10000);
    }
    // 开发模式会重复挂载组件，首帧合并到同一次检查，避免重复启动桌面进程。
    timeout = window.setTimeout(check, 0);
    return () => { alive=false; clearTimeout(timeout); };
  }, [page, desktop, accountRefresh, examples, sampleList]);

  // 网络较慢时离开页面、切换账号或进入预览，旧结果都不能覆盖当前工作区。
  useEffect(() => {
    if (page !== "wheels" || !accountKey || desktop || wheelError) return;
    let active = true;
    const timer = window.setTimeout(() => {
      void connectedDocument(accountName, accountKey).then(doc => {
        if (active) openDesktop(doc);
      }).catch(err => {
        if (active) setWheelError(err instanceof Error ? err.message : "无法打开本机轮盘。");
      });
    }, 0);
    return () => { active = false; window.clearTimeout(timer); };
  }, [page, accountKey, accountName, desktop, wheelError]);

  const navigation = <nav className="rail-group workspace-pages" aria-label="工作区">
    {nav.map(([id,label,icon]) => <button key={id} aria-current={page === id ? "page" : undefined} onClick={() => go(id)}>
      <Glyph name={icon} size={19}/>{label}</button>)}
  </nav>;

  function iconButton(icon: GlyphName, label: string, click: () => void, disabled = false) {
    return <button className="tool" type="button" title={label} aria-label={label} onClick={click} disabled={disabled}><Glyph name={icon}/></button>;
  }
  async function importFile(file: File | undefined, mode: "design" | "file" | "triggers" = "design") {
    if (!file) return;
    try {
      if (file.size > 8_000_000) throw new Error("文件超过 8 MB。");
      const text = await file.text();
      if (mode === "file") {
        const source = parseDesktopFile(text);
        if (!source.wheels.length) throw new Error("这个文件中没有轮盘。");
        open(null); openDesktop({name:file.name,file:source});
      } else if (mode === "triggers") {
        setPreview(readPreview(text)); setSource(file.name);
      } else {
        const next = decode(text);
        update(next); go("wheel"); notify("已载入方案，可撤销");
      }
    } catch (err) { notify(err instanceof Error ? err.message : "文件无效"); }
  }
  if (desktop) return <PreviewContext.Provider value={preview}>
    <div className={"studio" + (display.dark ? " is-dark" : "")} style={style}>
      <DesktopEditor source={desktop} navigation={desktop.accountKey ? navigation : undefined} wheelSync={account?.state === "enabled" && account.wheelSync} studio={data} download={download} close={()=>openDesktop(null)}/>
    </div>
  </PreviewContext.Provider>;
  return <PreviewContext.Provider value={preview}>
    <div className={"studio" + (display.dark ? " is-dark" : "") + (mobileNav ? " nav-open" : "")} style={style}>
      {mobileNav && <button className="nav-scrim" aria-label="收起导航" onClick={() => menu(false)}/>}
      <aside className="rail" id="scene-rail">
        <div className="brand"><span><Icon path="icons/logo.svg" size={23} color="#fff"/></span>Reflex<small>{previewOnly ? "网页预览" : "网页版"}</small></div>
        {navigation}
        {wheel && <><div className="rail-heading"><span>草稿场景</span>{iconButton("plus", "新建应用场景", () => {menu(false);open("new");}, scenes.length >= 33)}</div>
        <nav className="rail-group scene-nav" aria-label="应用场景">
          {scenes.map(app => <button key={app.id} aria-current={wheel && app.id === scene.id} onClick={() => go("wheel",app.id)}>
            <SceneIcon scene={app} size={18}/><span className="truncate">{app.name}</span>
            {wheel && app.id === scene.id && <i/>}
          </button>)}
        </nav></>}
        <div className="rail-footer rail-group">
          <button onClick={() => { menu(false);open("look"); }} aria-pressed={panel === "look"}><Glyph name="sliders"/>界面调节</button>
          <button onClick={() => update({ ...data, look: {...look, dark: !look.dark} })}>
            <Glyph name={look.dark ? "sun" : "moon"}/>{look.dark ? "浅色模式" : "深色模式"}</button>
        </div>
      </aside>
      {columns.divider(columns.rail)}
      <main className="studio-main">
        <header className="topline">
          <button className="tool nav-toggle" title="展开导航" onClick={() => menu(true)}><Glyph name="menu" size={21}/></button>
          <h1>{title}</h1>
          {wheel && <><Glyph name="next" size={15}/><button className="crumb truncate" onClick={() => open("edit")}>{scene.name}</button></>}
          <div className="top-actions">
            {wheel && !trial && <>
              <span className="save-status" title="仅保存在此浏览器，不影响日常配置">{saved ? "已存至浏览器" : "浏览器保存失败"}</span>
              {iconButton("undo", "撤销 (Ctrl+Z)", () => travel(false), !past.length)}
              {iconButton("redo", "重做 (Ctrl+Shift+Z)", () => travel(true), !future.length)}
              <span className="tool-sep"/>
              <button className="outline control" onClick={() => open("files")} aria-label="导入或导出"><Glyph name="download" size={16}/><span>导入 / 导出</span></button>
            </>}
            {wheel && <button className="primary control" onClick={() => test(!trial)}><Glyph name={trial ? "exit" : "play"} size={16}/>{trial ? "退出试用" : "试用轮盘"}</button>}
            {page === "triggers" && <>
              <div className="binding-source" role="group" aria-label="触发器数据源">
                <button aria-pressed={!examples} onClick={() => showExamples(false)}>本机</button>
                <button aria-pressed={examples} onClick={() => { if (!examples && canLeave()) showExamples(true); }}>预览</button>
              </div>
              {examples && <>
              <span className="save-status" title={source}>预览 · {preview.rows.length} 条</span>
              <label className="outline control"><Glyph name="upload" size={16}/><span>打开导出文件</span><input aria-label="打开导出文件" hidden type="file" accept=".json" onChange={e => {void importFile(e.target.files?.[0],"triggers"); e.target.value = "";}}/></label>
              </>}
            </>}
            {page === "blacklist" && <>
              {sampleList && <span className="save-status">示例进程，刷新后重置</span>}
              <div className="binding-source" role="group" aria-label="黑名单数据源">
                <button aria-pressed={!sampleList} onClick={() => { if (sampleList && canLeave()) setSampleList(false); }}>本机</button>
                <button aria-pressed={sampleList} onClick={() => { if (!sampleList && canLeave()) setSampleList(true); }}>预览</button>
              </div>
            </>}
          </div>
        </header>
        <div className="studio-body">
          {(page === "start" || page === "wheels") && <section className="binding-empty">
            <Glyph name="wheel" size={40}/>
            {page === "start" || !account || (account.state === "enabled" && !wheelError)
              ? <h2 role="status">正在读取本机轮盘…</h2>
              : account.state === "enabled" ? <>
                <h2>无法打开本机轮盘</h2><p role="alert">{wheelError}</p>
                <button className="primary control" onClick={() => setWheelError("")}>重新读取</button>
              </> : <>
                <h2>编辑本机轮盘</h2>
                <p>{account.state === "unavailable" ? account.error : account.state === "paused"
                  ? "账号同步已暂停。请在桌面端开启同步后再编辑本机轮盘。"
                  : "在本机 Reflex 登录并开启同步，即可直接调整 Chrome 等应用的日常轮盘。"}</p>
                <button className="primary control" onClick={() => go("account")}>前往账号与同步<Glyph name="next" size={16}/></button>
              </>}
            {account && page === "wheels" && <button className="outline control" onClick={() => go("wheel")}>打开浏览器草稿</button>}
          </section>}
          {wheel && <WheelStudio divider={columns.divider(columns.panel)} scene={scene} key={scene.id} look={display} edit={changeScene} trial={trial} onTrial={test}
            shortcuts={shortcuts} openShortcut={open} notify={notify} openScene={() => open("edit")}/>}
          {page === "gesture" && <GestureLab/>}
          {page === "triggers" && (examples ? <TriggerPage key={source} initialView="list"/>
            : <PreviewContext.Provider value={initial}>
              <DesktopBindings account={account} openAccount={() => go("account")}/>
            </PreviewContext.Provider>)}
          {page === "blacklist" && <ExcludedApplications account={account} openAccount={() => go("account")} preview={sampleList}/>}
          {page === "account" && <AccountWorkspace
            key={account?.state === "enabled" ? account.accountKey : account?.state}
            account={account} request={accountRequest} refresh={()=>refreshAccount(t=>t+1)} openWheels={()=>go("wheels")}
            openBindings={()=>go("triggers")} openBlacklist={()=>go("blacklist")}/>}
        </div>
      </main>
      {panel === "look" && <AppearancePanel look={look} looks={data.looks} comparing={comparing} compare={compare}
        close={() => open(null)} change={(next, looks, message) => {
          update({...data, look: next, looks});
          if (message) notify(message);
        }}>
        <h3>强调色</h3>
        <div className="swatches">{accents.map((a,i) => <button key={a[0]} onClick={() => update({...data,look:{...look,accent:i}})}
          aria-pressed={look.accent === i} aria-label={a[0]} style={{background:a[look.dark ? 2 : 1]}}>{look.accent === i && <Glyph name="check" size={16}/>}</button>)}</div>
        {wheel && !trial && columns.panel && <div className="column-settings">
          <div className="row-title">
            <h3>栏宽 · 像素</h3>
            <button disabled={!look.railWidth && !look.panelWidth}
              onClick={() => update({...data,look:{...look,railWidth:0,panelWidth:0}})}>恢复自适应</button>
          </div>
          <div className="width-fields">
            {[columns.rail, columns.panel].map(c => c && <WidthField key={c.key} column={c}
              change={width => update({...data,look:{...look,[c.key]:width}})}/>)}
          </div>
        </div>}
        {sliders.map(([key,label,min,max,unit]) => <label className="adjust" key={key}>
          <span>{label}<output>{look[key]}{unit}</output></span>
          <input type="range" min={min} max={max} value={look[key]} onChange={e => update({...data,look:{...look,[key]:Number(e.target.value)}},key)} />
        </label>)}
        <label className="option"><input type="checkbox" checked={look.labels} onChange={e => update({...data,look:{...look,labels:e.target.checked}})} />显示动作名称</label>
        <button className="outline control" onClick={() => update({...data,look:defaults})}><Glyph name="reset" size={16}/>还原界面默认值</button>
      </AppearancePanel>}
      {panel && typeof panel === "object" && <ShortcutDialog studio={{ ...data, shortcuts }} edit={panel} close={() => open(null)}
        finish={(next, message) => { update(next); open(null); notify(message); }}/>}
      {panel && typeof panel === "string" && panel !== "look" && <div className="modal-backdrop" onMouseDown={e => {if(e.target===e.currentTarget) open(null);}}>
        <section role="dialog" aria-modal="true" aria-label={panel === "files" ? "导入与导出" : "应用场景"} className="studio-dialog">
          <div className="row-title"><h2>{panel === "files" ? "导入与导出" : panel === "new" ? "新建应用场景" : "编辑场景"}</h2>{iconButton("x", "关闭", () => open(null))}</div>
          {panel === "files" ? <div className="file-options">
            <label><Glyph name="folder" size={20}/><div><b>打开桌面轮盘</b><small>选择 wheels.json，仅在当前页面编辑副本。</small></div>
              <input type="file" hidden accept=".json" onChange={e=>{void importFile(e.target.files?.[0],"file");e.target.value="";}}/></label>
            <button onClick={() => { download("reflex-design.json",encode(data)); open(null); }}>
              <Glyph name="download" size={20}/><div><b>导出网页方案</b><small>包含应用场景、自定义快捷键和已存外观，可重新导入。</small></div></button>
            <label><Glyph name="upload" size={20}/><div><b>导入网页方案</b><small>替换浏览器中的场景、快捷键及外观方案，可撤销。</small></div>
              <input type="file" hidden accept=".json" onChange={e => {void importFile(e.target.files?.[0]); e.target.value = "";}}/></label>
            <button onClick={() => {try { download("wheels.draft.json", wheelDraft(scenes, shortcuts)); open(null); }
              catch (err) {notify(err instanceof Error ? err.message : "导出失败");}}}>
              <Glyph name="wheel" size={20}/><div><b>导出桌面轮盘草案</b><small>仅含布局和动作，不会写入桌面配置或设置快捷键。</small></div></button>
          </div> : <SceneForm scene={panel === "new" ? undefined : scene} scenes={scenes} done={item => {
            const next = panel === "new" ? [...scenes, item!] : item ? scenes.map(s => s.id === item.id ? item : s) : scenes.filter(s => s.id !== scene.id);
            update({...data, scenes: next, current: item?.id ?? "general"}); go("wheel"); notify(item ? "场景已保存" : "已移除场景，可撤销");
          }}/>}
        </section>
      </div>}
      {(status || comparing) && <div className="toast" role="status">
        {comparing ? "正在对比「" + comparing.name + "」，松开返回" : status}
      </div>}
    </div>
  </PreviewContext.Provider>;
}

function SceneForm({scene,scenes,done}: {scene?: Scene; scenes: Scene[]; done: (next?: Scene) => void}) {
  const [name, setName] = useState(scene?.name ?? "");
  const [exe, setExe] = useState(scene?.process ?? "");
  const [inherit, setInherit] = useState(true);
  const [error, fail] = useState("");
  const general = scene?.id === "general";
  return <form className="scene-form" onSubmit={e => {
    e.preventDefault();
    const process = general ? "" : exe.trim().replace(/(\.exe)?$/i, ".exe");
    if (!general && !validProcess(process)) return fail("请输入应用的进程文件名。");
    if (scenes.some(s => s.id !== scene?.id && s.process.toLowerCase() === process.toLowerCase())) return fail("这个应用已有场景，请在左侧选择。");
    const title = name.trim() || process.slice(0,-4);
    if (!title || title.length > 30) return fail("场景名称应为 1 到 30 个字符。");
    done({ id: scene?.id ?? crypto.randomUUID(), name: title, process,
      slots: scene?.slots ?? (inherit ? scenes.find(s => s.id === "general")!.slots : directionsEmpty()) });
  }}>
    {!general && <label>应用进程<input autoFocus placeholder="例如 code.exe" required value={exe} onChange={e => setExe(e.target.value)}/></label>}
    <label>场景名称<input autoFocus={general} placeholder={exe.replace(/\.exe$/i,"") || "默认使用进程名"} maxLength={30} value={name} onChange={e => setName(e.target.value)}/></label>
    {!scene && <label className="option"><input type="checkbox" checked={inherit} onChange={e => setInherit(e.target.checked)}/>复制通用轮盘的布局</label>}
    {error && <span role="alert">{error}</span>}
    <div className="row-title">
      {scene && !general && <button type="button" className="delete" onClick={() => done()}>移除场景</button>}
      <button className="control primary" type="submit">{scene ? "保存" : "创建场景"}</button>
    </div>
  </form>;
}
function directionsEmpty() { return Array.from({length:8},() => slot("")); }
