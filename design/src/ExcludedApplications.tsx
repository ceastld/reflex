import { useEffect, useRef, useState } from "react";
import { accountRequest, type AccountStatus } from "./account";
import { addNames, validName } from "./exclusionNames";
import { Glyph } from "./Glyph";
import { Icon } from "./ui";
import "./exclusions.css";

const examples = [
  "gameclient-win64-shipping", "gameviewer", "genshinimpact", "htgame", "moonlight",
  "mumuplayer", "playtest", "steam", "vmware",
];
const suggestions = [...examples, "chrome", "code", "explorer", "notepad", "obs64", "winword"];

type Snapshot = { revision: string; excluded: string[] };
type Props =
  | { account: AccountStatus | null; openAccount: () => void; preview: boolean }
  | { preview: true };

function snapshot(value: unknown, key: string): Snapshot {
  const data = value as Snapshot & { accountKey: string };
  if (!data || data.accountKey !== key || typeof data.revision !== "string" || !/^[0-9a-f]{64}$/.test(data.revision)
    || !Array.isArray(data.excluded) || data.excluded.length > 64
    || !data.excluded.every(name => validName(name) && name === name.toLowerCase())
    || new Set(data.excluded).size !== data.excluded.length) {
    throw new Error("无法核对本机黑名单，请重新读取。");
  }
  return { revision: data.revision, excluded: data.excluded };
}

function sameNames(a: string[], b: string[]) {
  return a.length === b.length && a.every(name => b.includes(name));
}

export function ExcludedApplications(props: Props) {
  // 独立样式预览（?view=blacklist）不传账号参数，也不能发起本机请求。
  if (props.preview) return <Editor key="preview"/>;
  const { account, openAccount } = props;
  if (account?.state === "enabled") {
    return <Editor key={account.accountKey} accountKey={account.accountKey} name={account.name}/>;
  }
  return <section className="binding-empty">
    <Glyph name="shield" size={40}/>
    <h2>{account ? "查看本机黑名单" : "正在连接本机 Reflex…"}</h2>
    {account && <>
      <p>{account.state === "unavailable" ? account.error : account.state === "paused"
        ? "账号同步已暂停。在桌面端开启同步后即可查看。"
        : "在本机登录 Reflex 并开启同步后，即可调整日常配置的全局黑名单。也可以切到「预览」试用示例名单。"}</p>
      <button className="primary control" onClick={openAccount}>前往账号与同步<Glyph name="next" size={16}/></button>
    </>}
  </section>;
}

function Editor({ accountKey, name }: { accountKey?: string; name?: string }) {
  const [base, setBase] = useState<Snapshot | null>(accountKey ? null : { revision: "", excluded: examples });
  const [names, setNames] = useState<string[]>(accountKey ? [] : examples);
  const [query, setQuery] = useState<string | null>(null);
  const [active, setActive] = useState(0);
  const [busy, setBusy] = useState<"read" | "save" | null>(null);
  const [error, setError] = useState("");
  const [note, setNote] = useState("");
  const serial = useRef(0);
  const search = query?.trim().toLowerCase() ?? "";
  const dirty = !!base && (!!search || !sameNames(names, base.excluded));
  const matches = accountKey ? [] : suggestions.filter(n => !names.includes(n) && (n + ".exe").includes(search)).slice(0, 8);

  function accept(next: Snapshot) {
    setBase(next);
    setNames(next.excluded);
    setQuery(null);
    setActive(0);
    setError("");
  }

  function edit(next: string[], input: string | null = null) {
    serial.current++;
    setNames(next);
    setQuery(input);
    setActive(0);
    setNote("");
    setError("");
  }

  function add(input: string) {
    try { edit(addNames(names, input)); }
    catch (err) { setError((err as Error).message); }
  }

  async function load(save = false) {
    if (busy || (save && (!base || !dirty))) return;
    if (!save && dirty && !window.confirm("重新读取会放弃本页未保存的黑名单修改，继续吗？")) return;
    const ticket = ++serial.current;
    setBusy(save ? "save" : "read");
    setNote("");
    setError("");
    try {
      const excluded = save && search ? addNames(names, search) : names;
      if (!accountKey) {
        accept({ revision: "", excluded });
        setNote("已保存示例名单，仅在本页有效。");
        return;
      }
      const result = await accountRequest(save
        ? { op: "saveExclusions", accountKey, revision: base!.revision, excluded }
        : { op: "exclusions", accountKey }, () => serial.current === ticket);
      if (serial.current !== ticket) return;
      const next = snapshot(result, accountKey);
      if (save && !sameNames(excluded, next.excluded)) {
        throw new Error("本机名单与本次修改不一致，请核对后重新读取。");
      }
      accept(next);
      if (save) setNote("已保存到本机，桌面端将在空闲时载入并同步。");
    } catch (err) {
      if (serial.current === ticket) setError(err instanceof Error ? err.message : "无法核对本机黑名单。");
    } finally {
      if (serial.current === ticket) setBusy(null);
    }
  }

  useEffect(() => {
    if (!accountKey) return;
    const timer = window.setTimeout(() => void load(), 0);
    return () => { clearTimeout(timer); serial.current++; };
  }, [accountKey]);

  // 只在没有草稿且未打开添加框时静默读取。进入编辑后，在途的结果也须作废。
  useEffect(() => {
    if (!accountKey || dirty || busy || !base || query !== null || error) return;
    let alive = true, reading = false;
    const timer = window.setInterval(async () => {
      if (document.hidden || reading || !alive) return;
      reading = true;
      const ticket = ++serial.current;
      const current = () => alive && serial.current === ticket;
      try {
        const result = await accountRequest({ op: "exclusions", accountKey }, current);
        if (!current()) return;
        const fresh = snapshot(result, accountKey);
        if (fresh.revision !== base.revision) {
          accept(fresh);
          if (!sameNames(fresh.excluded, base.excluded)) setNote("已载入桌面端的最新黑名单。");
        }
      } catch (err) {
        if (current()) setError(err instanceof Error ? err.message : "自动刷新失败。");
      } finally { reading = false; }
    }, 30000);
    return () => { alive = false; clearInterval(timer); };
  }, [accountKey, base, busy, dirty, query, error]);

  useEffect(() => {
    if (!accountKey || !dirty) return;
    const warn = (event: BeforeUnloadEvent) => { event.preventDefault(); event.returnValue = true; };
    window.addEventListener("beforeunload", warn);
    return () => window.removeEventListener("beforeunload", warn);
  }, [accountKey, dirty]);

  return (
    <div className="exclusions" data-account-unsaved={(!!accountKey && dirty) || undefined}
      data-account-saving={busy === "save" || undefined}>
      <section aria-label={accountKey ? "本机黑名单" : "示例黑名单"}>
        <header>
          <div>
            <h2>全局触发器黑名单 {base && <span>{names.length} / 64</span>}</h2>
            <p>这些程序位于前台时，暂停当前配置档的键盘和鼠标触发器。</p>
          </div>
          <div className="exclusion-actions">
            {accountKey && <button disabled={!!busy} onClick={() => void load()}>
              <Glyph name="refresh" size={15}/>重新读取
            </button>}
            <button className="add-process" disabled={!!busy || !base} aria-expanded={query !== null}
              onClick={() => edit(names, query === null ? "" : null)}>
              {query === null ? "＋ 添加进程" : "收起"}
            </button>
          </div>
        </header>
        {base && (names.length === 0 ? <p>尚未添加进程</p> : (
          <ul>
            {names.map(n => (
              <li key={n}>
                <span className="truncate" title={n}>{n}</span>
                <button disabled={!!busy} aria-label={"移除 " + n} title={"移除 " + n}
                  onClick={() => edit(names.filter(item => item !== n), query)}>
                  <Icon path="icons/close.svg" size={14} color="currentColor" />
                </button>
              </li>
            ))}
          </ul>
        ))}
        {query !== null && (
          <form onSubmit={event => {
            event.preventDefault();
            add(search);
          }} onKeyDown={event => {
            if (!busy && event.key === "Escape" && !event.nativeEvent.isComposing) edit(names);
          }}>
            <strong>{accountKey ? "输入进程文件名，多个名称用英文分号隔开" : "选择示例进程或输入名称"}</strong>
            <div>
              <input autoFocus disabled={!!busy} aria-label="进程名" placeholder="chrome.exe;code.exe"
                value={query} onChange={event => edit(names, event.target.value)}
                onKeyDown={event => {
                  if (event.nativeEvent.isComposing || !matches.length) return;
                  if (event.key === "ArrowDown") setActive(Math.min(active + 1, matches.length - 1));
                  else if (event.key === "ArrowUp") setActive(Math.max(active - 1, 0));
                  else if (event.key === "Enter") add(matches[active]);
                  else return;
                  event.preventDefault();
                }} />
              <button disabled={!!busy || !search}>添加</button>
            </div>
            {matches.map((n, index) => (
              <button key={n} type="button" className="process-option" aria-current={index === active} onClick={() => add(n)}>
                <Icon path="icons/browser.svg" size={17} color="var(--ICON)" />{n}.exe
              </button>
            ))}
          </form>
        )}
        {error && <p role="alert">{error}</p>}
        <footer>
          <div>
            <strong>{accountKey ? <>本机日常配置 · <bdi>{name}</bdi></> : "示例预览"}</strong>
            <p role="status">{busy === "read" ? "正在读取…" : note || (dirty
              ? "有未保存的修改" : accountKey ? "黑名单随基础配置同步" : "仅在本页有效，不影响本机配置")}</p>
          </div>
          {base && dirty && <div className="exclusion-actions">
            <button disabled={!!busy} onClick={() => { accept(base); setNote(""); }}>还原</button>
            <button className="save" disabled={!!busy} onClick={() => void load(true)}>
              {busy === "save" ? "正在保存…" : accountKey ? "保存到本机" : "保存示例"}
            </button>
          </div>}
        </footer>
      </section>
    </div>
  );
}
