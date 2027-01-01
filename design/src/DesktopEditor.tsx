import { useEffect, useRef, useState, type ReactNode } from "react";
import { ActionLibrary } from "./ActionLibrary";
import { DesktopDial, type Place } from "./DesktopDial";
import { Glyph } from "./Glyph";
import { Icon } from "./ui";
import { ShortcutDialog } from "./ShortcutDialog";
import { asAction } from "./userShortcuts";
import { findAction, type Studio } from "./wheelModel";
import { accountRequest } from "./account";
import { parseDesktopFile, printDesktopFile, type DesktopFile } from "./desktopFile";
import { assignDesktop, clearDesktop, copyDesktopLayout, describeAction, desktopRings, inspectPosition,
  labelDesktop, openLayout, portableSlots, reopenLayout, slotsOf, swapDesktop, type WheelEdit } from "./desktopWheel";
import "./desktopEditor.css";

export type Document = { name: string; file: DesktopFile; accountKey?: string; revision?: string; portable?: ReturnType<typeof portableSlots> };

export async function connectedDocument(name:string, accountKey:string, changes?:{revision:string; file:DesktopFile}): Promise<Document> {
  const response = await accountRequest(changes
    ? {op:"saveWheels", accountKey, ...changes}
    : {op:"wheels", accountKey}) as {accountKey:string; revision:string; file:DesktopFile; portable?:unknown};
  if (response?.accountKey !== accountKey || !/^[a-f0-9]{64}$/.test(response.revision)) throw new Error("账号连接已改变，请重新打开。");
  const file = parseDesktopFile(JSON.stringify(response.file));
  if (!file.wheels.length) throw new Error("本机暂时没有可编辑的轮盘。");
  return {name,accountKey,revision:response.revision,file,portable:portableSlots(file, response.portable)};
}

type Props = { source:Document; navigation?:ReactNode; wheelSync?:boolean; studio:Studio; close:()=>void; download:(name:string, text:string)=>void };
const ringName = ["内圈","中圈","外圈"];

export function DesktopEditor({source, navigation, wheelSync, studio, close, download}:Props) {
  const [doc, replace] = useState(source);
  const [state, set] = useState(() => openLayout(source.file));
  const [past, undo] = useState<WheelEdit[]>([]);
  const [future, redo] = useState<WheelEdit[]>([]);
  const [error, showError] = useState("");
  const [mobile, menu] = useState(false);
  const [shortcut, record] = useState(false);
  const [creating, create] = useState(false);
  const [busy, wait] = useState(false);
  const [notice, report] = useState("");
  const timer = useRef(0);
  const [editingLabel, trackLabel] = useState(false);
  const dirty = editingLabel || state.file !== doc.file;
  const live = !!doc.accountKey;
  const { file, selected, layer } = state;
  const wheel = file.wheels[state.wheel];
  const apps = wheel.app_overrides ?? [];
  const application = apps[state.app]?.process ?? "通用布局";
  const places = slotsOf(state);
  const layers = [...new Set(places.flatMap(s => s.scene ? [s.scene] : []))];
  const rings = desktopRings(state);
  const { slot, inherited } = inspectPosition(state);
  const info = slot && describeAction(slot.action);
  const scope = !dirty && live ? doc.portable : undefined;
  const synced = scope && places.filter(place => scope.get(place)).length;
  const included = slot && scope?.get(slot);
  const position = ringName[selected.ring] + " · " + (selected.sector + 1) + " / " + rings[selected.ring].sectors;

  function notify(text:string) {
    clearTimeout(timer.current); report(text);
    timer.current = window.setTimeout(() => report(""), 3300);
  }
  function fail(e:unknown) { showError(e instanceof Error ? e.message : "操作未完成。"); }
  function edit(operation:()=>WheelEdit) {
    if (busy) return;
    try {
      const next = operation();
      if (next.file !== file) { undo(stack=>[...stack.slice(-49),state]); redo([]); }
      set(next); showError("");
    } catch(e) { fail(e); }
  }
  function travel(forward:boolean) {
    const from = forward ? future : past;
    if (busy || !from.length) return;
    (forward ? redo : undo)(from.slice(0,-1));
    (forward ? undo : redo)(stack=>[...stack,state]);
    set(from.at(-1)!); showError("");
  }
  function switchLayout(w:number, app?:number, name="") {
    edit(()=>openLayout(file,w,app,name)); menu(false); create(false);
  }
  function leave() {
    if (!busy && (!dirty || window.confirm("还有未保存的轮盘修改，确认放弃并返回？"))) close();
  }
  async function save(reload=false) {
    if (busy || (reload && dirty && !window.confirm("重新载入会放弃当前修改，继续吗？"))) return;
    wait(true); showError("");
    try {
      if (doc.accountKey && doc.revision) {
        const result = await connectedDocument(doc.name, doc.accountKey, reload ? undefined : {file,revision:doc.revision});
        const next = reopenLayout(state, result.file);
        replace(result); set(next); undo([]); redo([]);
        notify(reload ? "已重新载入本机轮盘" : "已保存到本机，Reflex 将在空闲时载入");
      } else {
        download("wheels.draft.json",printDesktopFile(file));
        replace({...doc,file}); notify("已生成桌面轮盘副本");
      }
    } catch(e) { fail(e); }
    finally { wait(false); }
  }
  useEffect(()=>{
    const block=(e:BeforeUnloadEvent)=>{ if (dirty) { e.preventDefault(); e.returnValue = true; } };
    window.addEventListener("beforeunload",block);
    return ()=>window.removeEventListener("beforeunload",block);
  },[dirty]);
  useEffect(()=>()=>clearTimeout(timer.current),[]);
  useEffect(() => {
    if (!doc.accountKey || busy || dirty || error || creating || shortcut) return;
    const key = doc.accountKey;
    let active = true, reading = false;
    const editing = () => document.hidden || document.activeElement?.matches("input,select,textarea,[contenteditable]")
      || document.querySelector(".desktop-editor :active");
    const id = window.setInterval(async () => {
      if (reading || editing()) return;
      reading = true;
      try {
        const fresh = await connectedDocument(doc.name, key);
        if (!active || editing() || fresh.revision === doc.revision) return;
        set(current => reopenLayout(current, fresh.file));
        replace(fresh); undo([]); redo([]);
        notify("已载入桌面端的新布局");
      } catch (reason) {
        if (active && !editing()) fail(reason);
      } finally { reading = false; }
    }, 30000);
    return () => { active = false; clearInterval(id); };
  }, [doc, busy, dirty, error, creating, shortcut]);
  useEffect(()=>{
    const key=(e:KeyboardEvent)=>{
      if (shortcut || busy) return;
      if (e.key==="Escape") { menu(false);create(false);showError(""); }
      if (!(e.ctrlKey || e.metaKey)) return;
      if (e.key.toLowerCase()==="z" && !(e.target instanceof HTMLInputElement)) {
        e.preventDefault(); travel(e.shiftKey);
      }
      if (e.key.toLowerCase()==="s") {
        e.preventDefault();
        if (e.target instanceof HTMLInputElement) e.target.blur();
        else void save();
      }
    };
    window.addEventListener("keydown",key);
    return ()=>window.removeEventListener("keydown",key);
  });

  function choose(place: Place, id:string) {
    const item = findAction(id, studio.shortcuts);
    if (item) edit(()=>assignDesktop(state,place,item));
  }

  return <div className={"desktop-editor" + (mobile ? " nav-open" : "")} aria-busy={busy} data-account-unsaved={dirty || undefined}>
    {mobile && <button className="nav-scrim" aria-label="收起导航" onClick={()=>menu(false)}/>}
    <aside className="rail">
      <div className="brand"><span><Icon path="icons/logo.svg" size={23} color="#fff"/></span>Reflex</div>
      {navigation ?? <button className="desktop-exit" onClick={leave} disabled={busy}><Glyph name="back" size={16}/>返回网页方案</button>}
      <div className="rail-heading">轮盘 · {file.wheels.length}</div>
      <select aria-label="选择桌面轮盘" value={state.wheel} onChange={e=>switchLayout(Number(e.target.value))}>
        {file.wheels.map((w,i)=><option key={w.id} value={i}>{w.name}</option>)}
      </select>
      <div className="rail-heading"><span>应用布局</span>
        <button className="tool" aria-label="复制到新应用" title="复制到新应用" disabled={apps.length>=32}
          onClick={()=>create(!creating)}><Glyph name="plus"/></button>
      </div>
      {creating && <form className="copy-app" onSubmit={e=>{
        e.preventDefault();
        const process = new FormData(e.currentTarget).get("process");
        edit(()=>{ const next=copyDesktopLayout(state,String(process)); create(false);menu(false);return next; });
      }}>
        <small>复制「{application}」到</small>
        <input autoFocus required name="process" maxLength={260} aria-label="目标应用进程" placeholder="例如 chrome.exe" />
        <button type="submit" className="control primary">复制布局</button>
      </form>}
      <nav className="rail-group scene-nav">
        {["通用布局",...apps.map(a=>a.process)].map((name,i)=><button key={i} title={name}
          aria-current={state.app===i-1} onClick={()=>switchLayout(state.wheel,i-1)}>
          <Glyph name={i ? "window" : "grid"} size={17}/><span className="truncate">{name}</span>{state.app===i-1 && <i/>}
        </button>)}
      </nav>
      <div className="rail-footer desktop-origin">
        <b>{live ? "本机配置" : "文件副本"}</b><span className="truncate">{doc.name}</span>
        <small>{live ? (wheelSync ? "轮盘同步已开启。程序、脚本和场景仅保存在本机。" : "轮盘同步未开启，可在桌面端的账号设置中开启。")
          : "仅在当前页面编辑，关闭前请下载副本。"}</small>
      </div>
    </aside>
    <main className="studio-main">
      <header className="topline">
        <button className="tool nav-toggle" aria-label="轮盘导航" onClick={()=>menu(true)}><Glyph name="menu"/></button>
        <h1>{live ? "本机轮盘" : "桌面轮盘"}</h1><Glyph name="next" size={15}/><span className="crumb truncate">{wheel.name}</span>
        <div className="top-actions">
          <span className="save-status">{dirty ? "有未保存的修改" : live ? "本机数据" : "文件副本"}</span>
          <button className="tool" title="撤销" disabled={!past.length || busy} onClick={()=>travel(false)}><Glyph name="undo"/></button>
          <button className="tool" title="重做" disabled={!future.length || busy} onClick={()=>travel(true)}><Glyph name="redo"/></button>
          {live && <button className="tool" title="重新载入本机轮盘" disabled={busy} onClick={()=>void save(true)}><Glyph name="refresh"/></button>}
          <button className="control primary" disabled={busy || (live && !dirty)}
            onClick={()=>void save()}><Glyph name={live?"save":"download"} size={16}/>
            {busy ? "处理中…" : live ? "保存到本机" : "下载副本"}</button>
        </div>
      </header>
      <div className="wheel-editor">
        <div className="wheel-canvas desktop-canvas">
          <div className="canvas-bar">
            <b className="truncate">{application}</b>
            {layers.length>0 && <select aria-label="选择场景层" value={layer} onChange={e=>switchLayout(state.wheel,state.app,e.target.value)}>
              <option value="">通用层</option>
              {layers.map(l=><option key={l} value={l}>{l}</option>)}
            </select>}
            <span className="slot-count">{rings.length} 圈 · {rings.reduce((n,r)=>n+r.slots.filter(Boolean).length,0)} 个动作</span>
          </div>
          <DesktopDial rings={rings} selected={selected} caption={application.replace(/\.exe$/i,"")}
            onSelect={place=>set(prev=>({...prev,selected:place}))} onSwap={(a,b)=>edit(()=>swapDesktop(state,a,b))}
            onAssign={choose}/>
          {synced !== undefined && <div className="layout-scope">
            <Glyph name="cloud" size={15}/>{wheelSync ? "随账号同步" : "可同步"} {synced} / {places.length} 个槽位
          </div>}
          <div className="desktop-hint">{layer ? "浅色位置继承通用层，放入新动作只覆盖当前场景" : "点击位置选动作，拖动可在不同圈之间交换"}</div>
        </div>
        <aside className="wheel-inspector">
          <div className="position-editor">
            <div className="row-title"><h2>当前位置</h2><span className="direction">{position}</span>
              <button className="tool clear" title="清空当前位置" disabled={!slot || inherited}
                onClick={()=>edit(()=>clearDesktop(state))}><Glyph name="trash" size={16}/></button>
            </div>
            {slot && info ? <div className="slot-field">
              <span className="current-icon"><Glyph name={info.icon} size={22}/></span>
              <div><label className="label-field">
                <input key={[state.wheel,state.app,layer,position,slot.label].join("/")} aria-label="轮盘显示名称"
                  maxLength={60} defaultValue={slot.label}
                  onChange={e=>trackLabel(e.currentTarget.value !== slot.label)}
                  onKeyDown={e=>{
                    if (e.key==="Escape") e.currentTarget.value=slot.label;
                    if (e.key==="Enter" || e.key==="Escape") e.currentTarget.blur();
                  }}
                  onBlur={e=>{trackLabel(false);const label=e.currentTarget.value;e.currentTarget.value=slot.label;edit(()=>labelDesktop(state,label));}}/>
                <Glyph name="pencil" size={13}/>
              </label>
              <small><span>{inherited ? "继承 · " : ""}{info.title}</span></small></div>
            </div> : <div className="empty-position">从动作库选择动作</div>}
            {live && slot && (dirty || included !== undefined) && <div className="slot-scope" data-shared={!dirty && included && wheelSync}>
              {dirty ? "保存后重新核对同步范围" : included ? wheelSync ? "随账号同步" : "可同步 · 本机未开启" : "仅本机 · 此位置不上传"}
            </div>}
          </div>
          <ActionLibrary shortcuts={studio.shortcuts} destination={position} create={()=>record(true)}
            assign={item=>edit(()=>assignDesktop(state,selected,item))}/>
        </aside>
      </div>
    </main>
    {shortcut && <ShortcutDialog edit={{index:0}} studio={studio} close={()=>record(false)}
      direct={{target:application+" · "+position,save:item=>{edit(()=>assignDesktop(state,selected,asAction(item)));record(false);}}}/>}
    {error ? <button className="toast desktop-error" role="alert" onClick={()=>showError("")}>{error} ×</button>
      : notice && <div className="toast" role="status">{notice}</div>}
  </div>;
}
