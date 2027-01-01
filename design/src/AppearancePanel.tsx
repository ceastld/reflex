import { useEffect, useState, type ReactNode } from "react";
import { Glyph } from "./Glyph";
import { accents, defaults, lookNameError, maxLooks, type Look, type SavedLook } from "./wheelModel";

type Props = {
  look: Look;
  looks: SavedLook[];
  comparing: SavedLook | null;
  compare: (item: SavedLook | null) => void;
  change: (look: Look, looks: SavedLook[], message?: string) => void;
  close: () => void;
  children: ReactNode;
};

function equalLook(a: Look, b: Look) {
  return (Object.keys(defaults) as (keyof Look)[]).every(key => a[key] === b[key]);
}

function Sample({ look }: { look: Look }) {
  const accent = accents[look.accent][look.dark ? 2 : 1];
  const paper = look.dark ? "#1d222e" : "#fff";
  const base = look.dark ? "#404b60" : "#d5deee";
  return <svg aria-hidden="true" height="38" width="38" viewBox="0 0 40 40">
    <rect width="40" height="40" rx="9" fill={look.dark ? "#151922" : "#f0f4fc"} />
    <g transform={`translate(20 20) scale(${look.size / 120})`}>
      <circle r="18" fill={base} />
      <path d="M0 0-6.89-16.63a18 18 0 0 1 13.78 0Z" fill={accent} />
      {Array.from({length: 8}, (_, i) => <path key={i} d="M0 0V-18"
        transform={`rotate(${i * 45 + 22.5})`} stroke={paper} strokeWidth={look.gap / 8 + .5}/>)}
      <circle r={18 * look.hub / 100} fill={paper} />
      <circle r="3" fill={accent} />
    </g>
  </svg>;
}

export function AppearancePanel({ look, looks, comparing, compare, change, close, children }: Props) {
  const [list, showList] = useState(false);
  const [draft, rename] = useState<string | null>(null);
  const [error, fail] = useState("");
  const [right, setRight] = useState(false);
  const match = looks.find(item => equalLook(look, item.look));
  const name = draft ?? match?.name ?? "";
  const full = !match && looks.length >= maxLooks;
  useEffect(() => { rename(null); fail(""); }, [look, looks]);
  let n = 1;
  while (looks.some(item => item.name === "方案 " + n)) n++;
  const suggest = "方案 " + n;
  const theme = look.dark ? "切换到浅色" : "切换到深色";
  const move = right ? "面板移到左侧" : "面板移到右侧";

  useEffect(() => {
    const end = () => compare(null);
    window.addEventListener("blur", end);
    document.addEventListener("visibilitychange", end);
    return () => {
      window.removeEventListener("blur", end);
      document.removeEventListener("visibilitychange", end);
      end();
    };
  }, [compare]);

  function save() {
    if (full) return;
    const title = match ? name : name || suggest;
    const reason = lookNameError(title, looks.filter(item => item !== match));
    if (reason) return fail(reason);
    if (match) {
      change(look, looks.map(item => item === match ? {...item, name: title.trim()} : item), "已重命名外观");
    } else {
      change(look, [{name: title.trim(), look: {...look}}, ...looks], "已保存外观「" + title.trim() + "」");
    }
  }

  return <aside aria-label="界面调节" className={"look-panel" + (right ? " on-right" : "")}>
    <div className="row-title">
      <h2>界面调节</h2>
      <button className="tool" aria-label={theme} title={theme} onClick={() => change({...look,dark:!look.dark}, looks)}>
        <Glyph name={look.dark ? "sun" : "moon"} size={17}/>
      </button>
      <button className="tool move-look" aria-label={move} title={move} onClick={() => setRight(!right)}>
        <Glyph name={right ? "back" : "forward"} size={17}/>
      </button>
      <button className="tool" aria-label="关闭界面调节" title="关闭" onClick={close}><Glyph name="x" size={18}/></button>
    </div>
    <div className="look-modes" role="group" aria-label="外观设置">
      <button aria-pressed={!list} onClick={() => showList(false)}>调整参数</button>
      <button aria-pressed={list} onClick={() => showList(true)}>外观方案{looks.length > 0 && <span>{looks.length}</span>}</button>
    </div>
    {!list ? <div className="look-controls">{children}</div> : <div className="look-library">
      <form onSubmit={e => {e.preventDefault(); save();}}>
        <input aria-label="外观方案名称" placeholder={match?.name ?? suggest} maxLength={24} value={name}
          disabled={full} onFocus={e => e.currentTarget.select()} onChange={e => {rename(e.target.value);fail("");}}/>
        <button className="control primary" type="submit" disabled={full || name.trim() === match?.name}>
          {match ? "重命名" : "保存当前"}
        </button>
      </form>
      {error && <p role="alert">{error}</p>}
      <p>{full ? "已保存 " + maxLooks + " 套，移除一套后可继续添加。" : match ? "已保存当前外观，可修改上方名称。" : "仅保存外观，保留当前轮盘的动作。"}</p>
      {looks.length > 0 && <p className="look-tip">按住眼睛图标对比，点名称应用。</p>}
      <div className="look-list">
        {looks.map(item => {
          const same = item === match;
          const title = "按住对比「" + item.name + "」";
          const remove = "移除外观「" + item.name + "」";
          const active = comparing === item;
          const end = () => { if (active) compare(null); };
          return <div className={"look-entry" + (active ? " comparing" : "")} key={item.name}>
            <button className="apply-look" aria-pressed={same} aria-label={"应用外观「" + item.name + "」"}
              title={item.name} onClick={() => { if (!same) change(item.look, looks, "已应用外观「" + item.name + "」"); }}>
              <Sample look={item.look}/>
              <span><b className="truncate">{item.name}</b>
                <small>{item.look.dark ? "深色" : "浅色"} · {item.look.size}%</small>
              </span>
              {same && <Glyph name="check" size={15}/>}
            </button>
            <button className="tool compare-look" title={title} aria-label={title} aria-pressed={active}
              onPointerDown={e => {
                if (e.button !== 0 || !e.isPrimary) return;
                e.currentTarget.setPointerCapture(e.pointerId);
                compare(item);
              }}
              onPointerUp={end} onPointerCancel={end} onLostPointerCapture={end} onBlur={end}
              onKeyDown={e => {
                if (e.key === " " || e.key === "Enter") { e.preventDefault(); if (!e.repeat) compare(item); }
              }}
              onKeyUp={e => { if (e.key === " " || e.key === "Enter") end(); }}>
              <Glyph name="eye" size={17}/>
            </button>
            <button className="tool clear" title={remove} aria-label={remove}
              onClick={() => change(look, looks.filter(t => t !== item), "已移除外观，可撤销")}>
              <Glyph name="trash" size={15}/>
            </button>
          </div>;
        })}
      </div>
    </div>}
  </aside>;
}
