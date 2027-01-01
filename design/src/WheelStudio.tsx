import { useEffect, useRef, useState, type DragEvent, type PointerEvent, type ReactNode } from "react";
import { asAction, type ShortcutEdit, type UserShortcut } from "./userShortcuts";
import { Glyph } from "./Glyph";
import { directions, directionAt, library, findAction, slot, type Action, type Look, type Scene, type Slot } from "./wheelModel";

export function SceneIcon({ scene, size = 20 }: { scene: Scene; size?: number }) {
  const name = scene.process.toLowerCase();
  if (name === "chrome.exe") return <span className="chrome-symbol" style={{ width: size, height: size }} aria-hidden="true"/>;
  if (name === "explorer.exe") return <svg aria-hidden="true" width={size} height={size} viewBox="0 0 24 24">
    <path fill="#e6a226" d="M1 5q0-2 2-2h7l3 3h8q2 0 2 2v11H1Z"/>
    <path fill="#fff6d1" d="M3 8h18v7H3z"/><path fill="#f6c444" d="M1 10h22v9q0 2-2 2H3q-2 0-2-2Z"/>
    <path stroke="#9c6a1c" strokeWidth="1.5" strokeLinecap="round" d="M15 17h4"/>
  </svg>;
  return <Glyph name={scene.process ? "window" : "grid"} size={size} />;
}

// 与 WheelPosition 一致，0 从正上开始，顺时针增加。
function xy(deg: number, r: number) {
  return [250 + Math.sin(deg * Math.PI / 180) * r, 250 - Math.cos(deg * Math.PI / 180) * r] as const;
}
function sectorPath(index: number, inner: number, gap: number) {
  const outer = 236, round = 9;
  const start = index * 45 - 22.5, end = start + 45;
  const offset = (r: number) => Math.asin(gap / (2 * r)) * 180 / Math.PI;
  const corner = (r: number) => round / r * 180 / Math.PI;
  const p = (deg: number, radius: number) => xy(deg, radius).join(" ");
  const a = start + offset(outer), b = end - offset(outer);
  const c = end - offset(inner), d = start + offset(inner);
  return [
    "M", p(a + corner(outer), outer), "A", outer, outer, 0, 0, 1, p(b - corner(outer), outer),
    "Q", p(b, outer), p(end - offset(outer-round), outer-round),
    "L", p(end - offset(inner+round), inner+round), "Q", p(c, inner), p(c - corner(inner), inner),
    "A", inner, inner, 0, 0, 0, p(d + corner(inner), inner), "Q", p(d, inner), p(start + offset(inner+round), inner+round),
    "L", p(start + offset(outer-round), outer-round), "Q", p(a, outer), p(a + corner(outer), outer), "Z",
  ].join(" ");
}

const media = "application/x-reflex-action";
type Props = {
  scene: Scene;
  shortcuts: UserShortcut[];
  openShortcut: (target: ShortcutEdit) => void;
  divider: ReactNode;
  look: Look;
  trial: boolean;
  onTrial: (trial: boolean) => void;
  edit: (scene: Scene) => void;
  openScene: () => void;
  notify: (status: string) => void;
};

export function WheelStudio({ scene, shortcuts, openShortcut, divider, look, trial, onTrial, edit, openScene, notify }: Props) {
  const [selected, select] = useState(0);
  const [group, setGroup] = useState<"全部" | Action["group"]>("全部");
  const [query, search] = useState("");
  const [hover, setHover] = useState(-1);
  const [drag, setDrag] = useState(-1);
  const [aim, setAim] = useState(-1);
  const [result, setResult] = useState("");
  const [zoom, setZoom] = useState(100);
  const svg = useRef<SVGSVGElement>(null);
  const activePointer = useRef<number | null>(null);
  const list = useRef<HTMLDivElement>(null);
  const previousCount = useRef(shortcuts.length);
  useEffect(() => {
    if (shortcuts.length > previousCount.current) {
      setGroup("全部"); search("");
      if (list.current) list.current.scrollTop = 0;
    } else if (!shortcuts.length && group === "自定义") setGroup("全部");
    previousCount.current = shortcuts.length;
  }, [shortcuts.length, group]);
  const current = scene.slots[selected];
  const action = findAction(current.id, shortcuts);
  const needle = query.trim().toLowerCase().replace(/\s*\+\s*/g, "+");
  const items = [...shortcuts.map(asAction), ...library].filter(item => (group === "全部" || group === item.group)
    && [item.name, item.keys, item.group, item.verb].join(" ").toLowerCase().includes(needle));
  const scale = look.size * zoom / 10000;
  const size = `min(100cqmin, ${scale * 92}cqmin, ${scale * 520}px)`;
  const radius = look.hub * 2.36;
  const labelRadius = radius + (236 - radius) * .53;
  const active = trial ? aim : (hover >= 0 ? hover : selected);

  useEffect(() => {
    setResult(""); setAim(-1); activePointer.current = null;
    if (!trial) return;
    const end = (e: KeyboardEvent) => { if (e.key === "Escape") onTrial(false); };
    window.addEventListener("keydown", end);
    return () => window.removeEventListener("keydown", end);
  }, [trial, onTrial]);
  function replace(next: Slot, index = selected) {
    const slots = [...scene.slots];
    slots[index] = next;
    edit({ ...scene, slots });
    select(index);
  }
  function exchange(a: number, b: number) {
    if (a === b || a < 0 || b < 0) return;
    const slots = [...scene.slots];
    [slots[a], slots[b]] = [slots[b], slots[a]];
    edit({ ...scene, slots });
    select(b);
  }
  function assign(item: Action, index = selected) {
    if (scene.slots[index].id === item.id) return;
    replace({ id: item.id, label: item.name }, index);
    notify(directions[index] + " · 已设置为" + item.name);
  }
  function pointAt(x: number, y: number) {
    const bounds = svg.current!.getBoundingClientRect();
    const units = 500 / Math.min(bounds.width, bounds.height);
    const dx = (x - bounds.left - bounds.width / 2) * units;
    const dy = (y - bounds.top - bounds.height / 2) * units;
    if (!trial && Math.hypot(dx, dy) > 241) return -1;
    return directionAt(dx, dy, radius);
  }
  function finishTrial(i: number) {
    const item = scene.slots[i];
    setResult(!item ? "已取消" : directions[i] + " · " + (item.id ? item.label || findAction(item.id, shortcuts)?.name : "未设置动作"));
    setAim(-1);
  }
  function begin(e: PointerEvent<SVGSVGElement>) {
    if (activePointer.current !== null || e.button !== 0) return;
    const index = pointAt(e.clientX, e.clientY);
    if (!trial && index < 0) return;
    e.currentTarget.setPointerCapture(e.pointerId);
    activePointer.current = e.pointerId;
    if (trial) { setAim(index); setResult(""); }
    else { select(index); setDrag(index); }
  }
  function resetDrag() { setHover(-1); setDrag(-1); setAim(-1); activePointer.current = null; }
  function drop(e: DragEvent) {
    e.preventDefault();
    const index = pointAt(e.clientX, e.clientY);
    const item = findAction(e.dataTransfer.getData(media), shortcuts);
    if (index >= 0 && item && !trial) assign(item, index);
    resetDrag();
  }
  return <div className={"wheel-editor" + (trial ? " testing" : "")}>
    <div className="wheel-canvas">
      <div className="canvas-bar">
        <button className="scene-button" onClick={openScene} title="修改应用和名称">
          <SceneIcon scene={scene} size={19} />
          <strong>{scene.process || "所有应用"}</strong>
          <Glyph name="pencil" size={14} />
        </button>
        <span className="slot-count">{scene.slots.filter(item => item.id).length} / 8 已配置</span>
      </div>
      <div className="wheel-space">
        <div className="wheel-art" style={{ width: size }}>
          <svg className="wheel-dial" viewBox="0 0 500 500" ref={svg} aria-label={scene.name + "轮盘"}
            onPointerDown={begin}
            onPointerMove={e => {
              if (activePointer.current !== e.pointerId) return;
              const i = pointAt(e.clientX,e.clientY);
              if (trial) setAim(i); else setHover(i);
            }}
            onPointerUp={e => {
              if (activePointer.current !== e.pointerId) return;
              const i = pointAt(e.clientX,e.clientY);
              if (trial) finishTrial(i); else exchange(drag, i);
              resetDrag();
            }}
            onLostPointerCapture={resetDrag}
            onPointerCancel={resetDrag}
            onDragOver={e => {
              if (!trial && e.dataTransfer.types.includes(media)) {
                e.preventDefault(); e.dataTransfer.dropEffect = "copy";
                setHover(pointAt(e.clientX,e.clientY));
              }
            }}
            onDragLeave={e => {if (!e.currentTarget.contains(e.relatedTarget as Node | null)) setHover(-1);}}
            onDrop={drop}
          >
            <circle cx="250" cy="250" r="241" className="wheel-base" />
            {scene.slots.map((item,i) => {
              const a = findAction(item.id, shortcuts);
              const label = item.label.trim() || a?.name || "添加动作";
              const [x,y] = xy(i * 45, labelRadius);
              return <g key={i} className={"slice" + (active === i ? " chosen" : "") + (!a ? " empty" : "")}
                role="button" tabIndex={0} aria-pressed={active === i} aria-label={directions[i] + " · " + label}
                onKeyDown={e => {
                  if (e.key === "Enter" || e.key === " ") { e.preventDefault(); if (trial) finishTrial(i); else select(i); }
                }}
                onClick={e => { if (e.detail === 0) { if (trial) finishTrial(i); else select(i); } }}>
                <title>{directions[i]} · {label}</title>
                <path d={sectorPath(i, radius, look.gap)} />
                <g transform={"translate(" + x + " " + (y + (look.labels ? -12 : 0)) + ")"}>
                  <g transform={"translate(" + (-look.icon/2) + " " + (-look.icon/2) + ")"}>
                    <Glyph name={a?.icon ?? "plus"} size={look.icon} />
                  </g>
                  {look.labels && <text y={look.icon / 2 + 23} textAnchor="middle"
                    fontSize={Math.min(look.label, 99 / label.length)}>{label}</text>}
                </g>
              </g>;
            })}
            <circle cx="250" cy="250" r={radius - look.gap - 1} className="wheel-hub" />
          </svg>
          <div className="hub-content" style={{ width: 2 * (radius - look.gap) / 5 + "%" }}>
            <SceneIcon scene={scene} size={40} />
            <b>{scene.name}</b>
          </div>
        </div>
      </div>
      <div className="canvas-bottom">
        {trial ? <div className="trial-instructions" role="status">
          <b>{aim < 0 ? result || "按住圆心，划向一个动作后松开" : scene.slots[aim].label || directions[aim]}</b>
          <span>试用不会执行动作，按 Esc 退出</span>
        </div> : <>
          <div className="zoom">
            <button className="tool" title="缩小" disabled={zoom <= 65} onClick={() => setZoom(zoom - 5)}><Glyph name="minus" size={16} /></button>
            <button className="zoom-value" title="还原缩放" onClick={() => setZoom(100)}>{zoom}%</button>
            <button className="tool" title="放大" disabled={zoom >= 120} onClick={() => setZoom(zoom + 5)}><Glyph name="plus" size={16} /></button>
          </div>
          <span className="canvas-hint"><Glyph name="mouse" size={15} />点击扇区换动作，拖动扇区交换位置</span>
        </>}
      </div>
    </div>
    {divider}
    {!trial && <aside className="wheel-inspector" id="action-panel">
      <div className="position-editor">
        <div className="row-title"><h2>当前位置</h2>
          <span className="direction"><span style={{ transform: "rotate(" + selected * 45 + "deg)" }}>↑</span>{directions[selected]}方</span>
          <button className="tool clear" title="清空当前位置" disabled={!action} onClick={() => replace(slot(""))}><Glyph name="trash" size={16}/></button>
        </div>
        {action ? <div className="slot-field">
          <span className="current-icon"><Glyph name={action.icon} size={22}/></span>
          <div>
            <label className="label-field">
              <input aria-label="轮盘显示名称" maxLength={12} placeholder={action.name} value={current.label}
                onChange={e => replace({ ...current, label: e.currentTarget.value })}
                onBlur={() => { if (!current.label.trim()) replace({ ...current, label: action.name }); }} />
              <Glyph name="pencil" size={13}/>
            </label>
            <small>{action.keys ? "快捷键" : "EaClip"}<span title={action.keys || action.name}>{action.keys || action.name}</span></small>
          </div>
        </div> : <div className="empty-position">从下方选择动作，填入此位置</div>}
      </div>
      <div className="library-tools">
        <div className="row-title"><h2>动作库</h2><span className="small-count">{items.length}</span>
          <button className="new-shortcut" onClick={() => openShortcut({ index: selected })}>
            <Glyph name="plus" size={15}/>新建快捷键
          </button>
        </div>
        <div className="searchbox"><Glyph name="search" size={17}/>
          <input type="search" placeholder="搜索动作或快捷键" aria-label="搜索动作或快捷键"
            value={query} onChange={e => search(e.target.value)}/>
        </div>
        <div className={"filters" + (shortcuts.length ? " with-custom" : "")}>
          {(["全部","浏览器","编辑","EaClip","自定义"] as const).map(category =>
            (category !== "自定义" || shortcuts.length > 0) && <button key={category} aria-pressed={category === group}
              onClick={() => setGroup(category)}>{category}</button>)}
        </div>
      </div>
      <div className="library-list" ref={list}>
        {items.map(item => <div key={item.id} className="action-entry">
          <button className="library-row" draggable
            title={item.name + " · " + (item.keys || "EaClip") + "，放到" + directions[selected] + "方，或拖到其他位置"}
            aria-pressed={current.id === item.id}
            onDragStart={e => {e.dataTransfer.setData(media,item.id); e.dataTransfer.effectAllowed = "copy";}}
            onDragEnd={resetDrag}
            onClick={() => assign(item)}>
            <Glyph name={item.icon} size={18}/><span>{item.name}</span>
            {current.id === item.id ? <Glyph name="check" size={17}/> : <small>{item.keys ?? "EaClip"}</small>}
          </button>
          {item.group === "自定义" && <button className="tool edit-shortcut" aria-label={"编辑快捷键「" + item.name + "」"}
            title="编辑快捷键" onClick={() => openShortcut({ index: selected, existing: shortcuts.find(s => s.id === item.id) })}>
            <Glyph name="pencil" size={15}/>
          </button>}
        </div>)}
        {!items.length && <div className="library-empty">没有匹配的动作
          <button onClick={() => {search("");setGroup("全部");}}>清除筛选</button></div>}
      </div>
    </aside>}
  </div>;
}
