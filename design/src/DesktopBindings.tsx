import { useEffect, useMemo, useRef, useState } from "react";
import { accountRequest, type AccountStatus } from "./account";
import { DISABLED, type Row } from "./data";
import { desktopRows } from "./readPreview";
import { Glyph } from "./Glyph";
import { TriggerPage } from "./TriggerPage";
import "./desktopBindings.css";

type Snapshot = { accountKey: string; revision: string; rows: Row[] };

function snapshot(value: unknown, key: string): Snapshot {
  const data = value as Snapshot;
  if (!data || data.accountKey !== key || typeof data.revision !== "string" || !/^[0-9a-f]{64}$/.test(data.revision)) {
    throw new Error("无法核对本机触发器，请刷新账号状态。");
  }
  return { accountKey: key, revision: data.revision, rows: desktopRows(data.rows) };
}

type Props = { account: AccountStatus | null; openAccount: () => void };

export function DesktopBindings({ account, openAccount }: Props) {
  if (account?.state === "enabled") {
    return <Editor key={account.accountKey} accountKey={account.accountKey} name={account.name} gestureSync={account.gestureSync}/>;
  }
  return <section className="binding-empty">
    <Glyph name="keyboard" size={40}/>
    <h2>{account ? "查看本机触发器" : "正在连接本机 Reflex…"}</h2>
    {account && <>
      <p>{account.state === "unavailable" ? account.error : account.state === "paused"
        ? "账号同步已暂停。在桌面端开启同步后即可查看。"
        : "在这台电脑上登录 Reflex 并开启同步，即可查看和调整日常使用的手势、快捷键与应用范围内的触发器。"}</p>
      <button type="button" className="primary control" onClick={openAccount}>前往账号与同步<Glyph name="next" size={16}/></button>
    </>}
  </section>;
}

function Editor({ accountKey, name, gestureSync }: { accountKey: string; name: string; gestureSync?: boolean }) {
  const [onlyGestures, setOnlyGestures] = useState(false);
  const [base, setBase] = useState<Snapshot | null>(null);
  const [enabled, setEnabled] = useState<Record<string, boolean>>({});
  const count = Object.keys(enabled).length;
  const [busy, setBusy] = useState<"read" | "save" | null>(null);
  const [error, setError] = useState("");
  const [note, setNote] = useState("");
  const serial = useRef(0);
  const rows = useMemo(() => base?.rows.map(row => {
    if (!Object.hasOwn(enabled, row.id)) return row;
    const on = enabled[row.id];
    return { ...row, enabled: on, facets: { ...row.facets, status: on ? "已启用" : DISABLED } };
  }) ?? [], [base, enabled]);

  const gestures = useMemo(() => rows.filter(row => row.gesture), [rows]);
  const eligible = gestures.filter(row => row.portableGesture).length;
  const scope = gestureSync === undefined ? "手势仅保存在本机" : (gestureSync
    ? "手势同步已开启" : "手势同步未开启") + " · " + eligible + " 条符合条件";

  // 刷新和写入只替换本次请求对应的快照。失败时保留原始版本和全部开关草稿。
  async function load(save = false) {
    if (busy || (save && (!base || !count))) return;
    if (!save && count && !window.confirm("重新读取会放弃本页未保存的开关修改，继续吗？")) return;
    const ticket = ++serial.current;
    setBusy(save ? "save" : "read");
    setNote("");
    setError("");
    try {
      const result = await accountRequest(save
        ? { op: "saveBindings", accountKey, revision: base!.revision, enabled }
        : { op: "bindings", accountKey });
      if (serial.current !== ticket) return;
      const next = snapshot(result, accountKey);
      if (save && Object.entries(enabled).some(([id, on]) =>
        !next.rows.some(row => row.id === id && row.enabled === on))) {
        throw new Error("本机状态与本次修改不一致，请核对后重新读取。");
      }
      setBase(next);
      setEnabled({});
      if (save) setNote("已保存到本机，桌面端将在空闲时载入。");
    } catch (err) {
      if (serial.current === ticket) setError(err instanceof Error ? err.message : "无法读取本机配置。");
    } finally {
      if (serial.current === ticket) setBusy(null);
    }
  }

  useEffect(() => {
    // 延迟一轮，以便 StrictMode 的第一次挂载能在发出请求前取消。
    const timer = window.setTimeout(() => void load(), 0);
    return () => { clearTimeout(timer); serial.current++; };
  }, []);

  useEffect(() => {
    if (count || busy || !base || error) return;
    let active = true;
    const timer = window.setInterval(async () => {
      if (document.hidden || !active) return;
      const ticket = ++serial.current;
      try {
        const value = await accountRequest({ op: "bindings", accountKey });
        if (!active || serial.current !== ticket) return;
        const fresh = snapshot(value, accountKey);
        if (fresh.revision !== base.revision) {
          setBase(fresh);
          setNote("已载入桌面端的最新配置。");
        }
      } catch (err) {
        if (active && serial.current === ticket) setError(err instanceof Error ? err.message : "自动刷新失败。");
      }
    }, 30000);
    return () => { active = false; clearInterval(timer); };
  }, [accountKey, base, busy, count, error]);

  useEffect(() => {
    if (!count) return;
    const warn = (event: BeforeUnloadEvent) => { event.preventDefault(); event.returnValue = true; };
    window.addEventListener("beforeunload", warn);
    return () => window.removeEventListener("beforeunload", warn);
  }, [count]);

  function toggle(row: Row) {
    if (busy || !row.editable || typeof row.id !== "string") return;
    serial.current++;
    const next = { ...enabled };
    if (Object.hasOwn(next, row.id)) delete next[row.id];
    else next[row.id] = !row.enabled;
    setEnabled(next);
    setNote("");
  }

  return <section className="binding-editor" aria-label="本机触发器" data-account-saving={busy === "save" || undefined} data-account-unsaved={!!count || undefined}>
    <header>
      <div className="binding-identity">
        <strong>本机日常配置 · <bdi>{name}</bdi></strong>
        <small role="status">{busy === "read" ? "正在读取…" : note || (count
          ? "有 " + count + " 处开关修改未保存" : "基础触发器随账号同步 · " + scope)}</small>
      </div>
      <div className="binding-actions">
        {(!!gestures.length || onlyGestures) && <button className="control outline gesture-filter"
          aria-pressed={onlyGestures} onClick={() => setOnlyGestures(!onlyGestures)}>
          <Glyph name="gesture" size={16}/>只看手势 · {gestures.length}
        </button>}
        {!!count && <button className="control outline" disabled={!!busy} onClick={() => {
          setEnabled({}); setNote("");
        }}>撤销修改</button>}
        <button className="control outline" disabled={!!busy} onClick={() => void load()}>
          <Glyph name="refresh" size={15}/>重新读取
        </button>
        <button className="control primary" disabled={!!busy || !count} onClick={() => void load(true)}>
          <Glyph name="save" size={15}/>{busy === "save" ? "正在保存…" : "保存到本机"}
        </button>
      </div>
    </header>
    {error && <div className="binding-error" role="alert">{error}{!!count && " 未保存的开关修改已保留。"}</div>}
    {base && <TriggerPage live={{ rows: onlyGestures ? gestures : rows, busy: !!busy, toggle, gestureSync }}/>}
  </section>;
}
