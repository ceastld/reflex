import { useEffect, useRef, useState, type KeyboardEvent } from "react";
import { Glyph } from "./Glyph";
import { keyFromCode, parseShortcut } from "./shortcut";
import { references, removeShortcut, saveShortcut, type ShortcutEdit, type UserShortcut } from "./userShortcuts";
import { directions, type Studio } from "./wheelModel";

type Props = {
  studio: Studio;
  edit: ShortcutEdit;
  close: () => void;
  finish?: (next: Studio, message: string) => void;
  direct?: { target: string; save: (item: UserShortcut) => void };
};

export function ShortcutDialog({ studio, edit, close, finish, direct }: Props) {
  const { existing, index } = edit;
  const [name, rename] = useState(existing && existing.name !== existing.keys ? existing.name : "");
  const [text, setText] = useState(existing?.keys ?? "");
  const [recording, record] = useState(false);
  const [held, hold] = useState<string[]>([]);
  const [error, fail] = useState("");
  const [removing, confirmRemoval] = useState(false);
  const dialog = useRef<HTMLDialogElement>(null);
  const input = useRef<HTMLInputElement>(null);
  const refs = existing ? references(studio, existing.id) : [];
  const scene = studio.scenes.find(s => s.id === studio.current)!;
  const position = directions[index] + "方";
  const selected = scene.slots[index];

  useEffect(() => {
    const node = dialog.current!;
    node.showModal();
    input.current?.focus();
    return () => node.close();
  }, []);

  function stop() { record(false); hold([]); }
  function capture(e: KeyboardEvent<HTMLInputElement>) {
    if (!recording) return;
    e.preventDefault(); e.stopPropagation();
    if (e.repeat || e.nativeEvent.isComposing) return;
    if (e.code === "Escape") { stop(); return; }
    const key = keyFromCode(e.code);
    if (!key) { fail("这个物理键无法准确录制，请手动填写。"); return; }
    if (/^(Control|Alt|Shift|Meta)(Left|Right)$/.test(e.code)) {
      hold(list => list.includes(e.code) ? list : [...list, e.code]);
      fail("");
      return;
    }
    const down = (base: string) => held.some(code => code.startsWith(base));
    if (down("Control") !== e.ctrlKey || down("Alt") !== e.altKey ||
        down("Shift") !== e.shiftKey || down("Meta") !== e.metaKey) {
      fail("修饰键未完整录到，请松开所有键再按一次。");
      return;
    }
    try {
      const value = parseShortcut([...held.map(keyFromCode), key].join("+"));
      setText(value.display); stop(); fail("");
    } catch (err) { fail((err as Error).message); }
  }

  function save(place: boolean) {
    if (recording) return;
    try {
      const keys = parseShortcut(text).display;
      if (!name.trim() && keys.length > 12) return fail("这个组合较长，请填写一个简短名称。");
      const item = { id: existing?.id ?? "user-" + crypto.randomUUID(), name: name.trim() || keys, keys };
      if (direct) { direct.save(item); return; }
      const next = saveShortcut(studio, item, place ? index : undefined);
      finish!(next, existing ? "已更新快捷键" : place ? "已放到" + position : "已加入自定义动作");
    } catch (err) { fail((err as Error).message); }
  }

  return <dialog className="studio-dialog shortcut-dialog" ref={dialog} aria-labelledby="shortcut-title"
    onCancel={e => { e.preventDefault(); if (recording) stop(); else close(); }}>
    <div className="row-title">
      <h2 id="shortcut-title">{existing ? "编辑快捷键" : "新建快捷键"}</h2>
      <button type="button" className="tool" aria-label="关闭快捷键编辑" onClick={close}><Glyph name="x"/></button>
    </div>
    {removing && existing ? <div className="remove-shortcut">
      <p>移除「{existing.name}」{refs.length ? "并清空引用它的 " + refs.length + " 个轮盘位置" : ""}？此操作可撤销。</p>
      <div className="shortcut-actions">
        <button type="button" className="control outline" onClick={() => confirmRemoval(false)}>取消</button>
        <button type="button" className="control primary" onClick={() => finish!(removeShortcut(studio, existing.id), "已移除快捷键，可撤销")}>确认移除</button>
      </div>
    </div> : <form onSubmit={e => { e.preventDefault(); save(!existing); }}>
      {direct ? <p className="shortcut-context">{direct.target}</p> : existing ? <p className="shortcut-context">{refs.length ? "将同步更新 " + refs.length + " 个位置，保留各自改过的标签。" : "这个快捷键暂时只在动作库中。"}
        {!!refs.length && <small>{refs.map(r => r.scene + " · " + directions[r.index]).join("、")}</small>}
      </p> : <p className="shortcut-context">{scene.name} · {position}{selected.id ? "，当前为「" + selected.label + "」" : "，当前为空"}</p>}
      <label htmlFor="shortcut-keys">按键组合</label>
      <div className={"shortcut-input" + (recording ? " listening" : "")}>
        <input id="shortcut-keys" ref={input} autoComplete="off" spellCheck={false}
          placeholder={recording ? "按下组合键，Esc 取消" : "例如 Ctrl+Shift+N"}
          value={recording ? held.map(keyFromCode).join("+") : text}
          readOnly={recording} onKeyDown={capture} onBlur={stop}
          onKeyUp={e => { if (recording) hold(list => list.filter(code => code !== e.code)); }}
          onChange={e => { setText(e.target.value); fail(""); }}/>
        <button type="button" aria-pressed={recording} onMouseDown={e => e.preventDefault()}
          onClick={() => {fail(""); if (recording) stop(); else {record(true);input.current?.focus();}}}>
          <Glyph name="keyboard" size={16}/>{recording ? "取消" : "录制"}
        </button>
      </div>
      <small>浏览器可能先执行 Ctrl+W 等组合，这类快捷键请直接手填。</small>
      <label htmlFor="shortcut-name">动作名称</label>
      <input id="shortcut-name" maxLength={12} placeholder="留空时用按键组合命名" value={name} onChange={e => {rename(e.target.value);fail("");}}/>
      {error && <p role="alert">{error}</p>}
      <div className="shortcut-actions">
        {direct ? null : existing ? <button type="button" className="remove" onClick={() => confirmRemoval(true)}>移除动作</button>
          : <button type="button" className="control outline" disabled={recording} onClick={() => save(false)}>仅加入动作库</button>}
        <button type="submit" className="control primary" disabled={recording}>{direct ? "放入当前位置" : existing ? "保存修改" : "保存到" + position}</button>
      </div>
    </form>}
  </dialog>;
}
