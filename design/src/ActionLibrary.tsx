import { useEffect, useRef, useState } from "react";
import { Glyph } from "./Glyph";
import { asAction, type UserShortcut } from "./userShortcuts";
import { library, type Action } from "./wheelModel";

export const actionMedia = "application/x-reflex-action";

type Props = {
  current?: string;
  shortcuts: UserShortcut[];
  destination: string;
  assign: (action: Action) => void;
  create: () => void;
  edit?: (item: UserShortcut) => void;
  resetDrag?: () => void;
};

export function ActionLibrary({ current, shortcuts, destination, assign, create, edit, resetDrag }: Props) {
  const [group, setGroup] = useState<"全部" | Action["group"]>("全部");
  const [query, search] = useState("");
  const list = useRef<HTMLDivElement>(null);
  const previousCount = useRef(shortcuts.length);
  useEffect(() => {
    if (shortcuts.length > previousCount.current) {
      setGroup("全部"); search("");
      if (list.current) list.current.scrollTop = 0;
    } else if (!shortcuts.length && group === "自定义") setGroup("全部");
    previousCount.current = shortcuts.length;
  }, [shortcuts.length, group]);
  const needle = query.trim().toLowerCase().replace(/\s*\+\s*/g, "+");
  const items = [...shortcuts.map(asAction), ...library].filter(item => (group === "全部" || group === item.group)
    && [item.name, item.keys, item.group, item.verb].join(" ").toLowerCase().includes(needle));
  return <>
    <div className="library-tools">
      <div className="row-title"><h2>动作库</h2><span className="small-count">{items.length}</span>
        <button className="new-shortcut" onClick={create}>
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
          title={item.name + " · " + (item.keys || "EaClip") + "，放到" + destination + "，或拖到其他位置"}
          aria-pressed={current === item.id}
          onDragStart={e => {e.dataTransfer.setData(actionMedia,item.id); e.dataTransfer.effectAllowed = "copy";}}
          onDragEnd={resetDrag}
          onClick={() => assign(item)}>
          <Glyph name={item.icon} size={18}/><span>{item.name}</span>
          {current === item.id ? <Glyph name="check" size={17}/> : <small>{item.keys ?? "EaClip"}</small>}
        </button>
        {item.group === "自定义" && edit && <button className="tool edit-shortcut" aria-label={"编辑快捷键「" + item.name + "」"}
          title="编辑快捷键" onClick={() => edit(shortcuts.find(s => s.id === item.id)!)}>
          <Glyph name="pencil" size={15}/>
        </button>}
      </div>)}
      {!items.length && <div className="library-empty">没有匹配的动作
        <button onClick={() => {search("");setGroup("全部");}}>清除筛选</button></div>}
    </div>
  </>;
}
