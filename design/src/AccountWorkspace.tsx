import { useEffect, useRef, useState } from "react";
import {
  syncLabels, syncProgress, type SyncProgress, type AccountSnapshot, type AccountStatus, type accountRequest,
} from "./account";
import { Glyph } from "./Glyph";
import "./account.css";

type Props = {
  account: AccountStatus | null;
  request: typeof accountRequest;
  refresh: () => void;
  openWheels: () => void;
  openBindings: () => void;
};

const themes = [["system", "跟随系统", "window"], ["light", "浅色", "sun"], ["dark", "深色", "moon"]] as const;
const sections = [["basic", "基础配置", "sliders"], ["gestures", "鼠标手势", "gesture"], ["wheels", "轮盘", "wheel"]] as const;

function Progress({ data }: { data: SyncProgress | "checking" | "failed" }) {
  if (data === "failed") return <p className="account-check-error">暂时无法核对同步状态，请重新读取或更新本机 Reflex。</p>;
  return <dl className="account-progress" aria-label="已保存配置的同步状态" aria-live="polite">
    {sections.map(([key, title, icon]) => {
      const state = data === "checking" ? null : data[key];
      return <div key={key}>
        <dt><Glyph name={icon} size={16}/>{title}</dt>
        <dd data-state={state}>{state ? syncLabels[state] : "正在核对…"}</dd>
      </div>;
    })}
  </dl>;
}

function addNames(current: string[], input: string) {
  const items = input.split(";").map(item => item.trim().toLowerCase()).filter(Boolean);
  if (!items.length) throw new Error("请输入进程文件名。");
  const next = [...current];
  const known = new Set(current.map(item => item.toLowerCase().replace(/\.exe$/, "")));
  for (const item of items) {
    const name = item.replace(/\.exe$/, "");
    if (!name || name === "." || name === ".." || name !== name.trim() || /[\p{Cc}\p{Cs}\/\\:*?"<>|]/u.test(item)
      || new TextEncoder().encode(name).length > 256) {
      throw new Error("请输入有效的进程文件名，例如 chrome.exe。");
    }
    if (known.has(name)) throw new Error("名单已包含「" + name + "」。");
    known.add(name);
    next.push(name);
  }
  if (next.length > 64) throw new Error("名单最多可添加 64 个进程。");
  return next.sort();
}

function snapshot(value: unknown, key: string) {
  const data = value as AccountSnapshot;
  if (data?.state !== "enabled" || data.accountKey !== key || typeof data.revision !== "string"
    || !/^\d+$/.test(data.revision) || ![null, "system", "light", "dark"].includes(data.theme)
    || !(data.excluded === null || (Array.isArray(data.excluded) && data.excluded.every(n => typeof n === "string")))
    || !Array.isArray(data.triggers) || data.triggers.some(item => !item || typeof item.id !== "string"
      || typeof item.title !== "string" || typeof item.message !== "string" || typeof item.enabled !== "boolean"
      || typeof item.action !== "string")) {
    throw new Error("无法核对账号配置，请刷新后重试。");
  }
  return data;
}

export function AccountWorkspace({ account, request, refresh, openWheels, openBindings }: Props) {
  const accountKey = account?.state === "enabled" ? account.accountKey : "";
  const [base, setBase] = useState<AccountSnapshot | null>(null);
  const [draft, setDraft] = useState<AccountSnapshot | null>(null);
  const [input, setInput] = useState("");
  const [filter, setFilter] = useState("");
  const [busy, setBusy] = useState<"read" | "settings" | "save" | null>(null);
  const [progress, setProgress] = useState<SyncProgress | "checking" | "failed">("checking");
  const [round, setRound] = useState(0);
  const editingCloud = busy === "save" || busy === "read";
  const gestureSync = account?.state === "enabled" && account.gestureSync;
  const wheelSync = account?.state === "enabled" && account.wheelSync;
  const [error, setError] = useState("");
  const [note, setNote] = useState("");
  const names = draft?.excluded ?? [];
  const dirty = !!(draft && base && (draft.theme !== base.theme || input.trim()
    || JSON.stringify(names) !== JSON.stringify(base.excluded ?? [])
    || draft.triggers.some((item, i) => item.enabled !== base.triggers[i].enabled)));

  const mounted = useRef(false);

  useEffect(() => {
    if (!dirty) return;
    const warn = (event: BeforeUnloadEvent) => {
      event.preventDefault();
      event.returnValue = true;
    };
    window.addEventListener("beforeunload", warn);
    return () => window.removeEventListener("beforeunload", warn);
  }, [dirty]);

  function accept(data: AccountSnapshot) {
    setBase(data);
    setDraft(data);
    setInput("");
    setError("");
    setNote("");
  }

  async function perform(op: "read" | "save" | "settings") {
    if (busy) return;
    if (op === "read" && dirty && !window.confirm("重新读取后会放弃未保存的账号修改。继续吗？")) return;
    setBusy(op);
    if (op !== "settings") setProgress("checking");
    setError("");
    setNote("");
    try {
      if (op === "settings") {
        await request({ op });
        setNote("已请求打开 Reflex 的「账号与同步」。");
      } else if (op === "read") {
        accept(snapshot(await request({ op, accountKey }, () => mounted.current), accountKey));
      } else if (base && draft && dirty) {
        const excluded = input.trim() ? addNames(names, input) : names;
        const enabled = Object.fromEntries(draft.triggers.filter((item, i) => item.enabled !== base.triggers[i].enabled)
          .map(item => [item.id, item.enabled]));
        const result = await request({ op, accountKey, revision: base.revision, theme: draft.theme, excluded, enabled },
          () => mounted.current);
        accept(snapshot(result, accountKey));
        setNote("已保存到账号。桌面端会在空闲时同步。");
      }
    } catch (reason) {
      setError(reason instanceof Error ? reason.message : "账号操作失败，请稍后重试。");
    } finally {
      setBusy(null);
      if (op !== "settings") setRound(n => n + 1);
    }
  }

  // 外层用账号与同步状态作为组件 key。轮询刷新相同账号时保留未保存的编辑。
  useEffect(() => {
    if (!accountKey) return;
    mounted.current = true;
    const timer = window.setTimeout(() => void perform("read"), 0);
    return () => { mounted.current = false; window.clearTimeout(timer); };
  }, [accountKey]);

  // 基础配置读取可能因冲突失败。独立核对各项，兼容不支持核对的旧版桌面端。
  useEffect(() => {
    if (!accountKey || editingCloud || !round) return;
    let active = true;
    setProgress("checking");
    void request({ op: "progress", accountKey }, () => active).then(value => {
      if (active) setProgress(syncProgress(value, accountKey));
    }).catch(() => { if (active) setProgress("failed"); });
    return () => { active = false; };
  }, [accountKey, editingCloud, round, gestureSync, wheelSync, request]);

  // 有草稿或出现错误时仅核对已保存的内容，避免覆盖正在编辑的配置。
  useEffect(() => {
    if (!accountKey || busy || !round) return;
    let active = true;
    let reading = false;
    const id = window.setInterval(async () => {
      if (document.hidden || reading) return;
      reading = true;
      try {
        if (dirty || !base || error) return;
        const latest = snapshot(await request({ op: "read", accountKey }, () => active), accountKey);
        if (active && latest.revision !== base.revision) {
          accept(latest);
          setNote("已载入账号的最新修改。");
        }
      } catch (reason) {
        if (active) setError(reason instanceof Error ? reason.message : "无法刷新账号配置。");
      } finally {
        reading = false;
        if (active) setRound(n => n + 1);
      }
    }, 30000);
    return () => { active = false; window.clearInterval(id); };
  }, [accountKey, dirty, busy, base, error, round, request]);

  function edit(update: Partial<AccountSnapshot>) {
    if (draft) setDraft({ ...draft, ...update });
    setNote("");
  }

  const linked = account?.state === "paused" || account?.state === "enabled";
  const blocked = busy !== null;
  const title = !account ? "正在检查本机账号" : linked ? account.name
    : account.state === "signed_out" ? "连接 Reflex 账号" : "暂时无法连接";
  const description = !account ? "" : account.state === "signed_out"
    ? "在这台电脑的 Reflex 中登录账号并开启同步，随后可在这里编辑账号配置。"
    : account.state === "unavailable" ? account.error
      : account.state === "paused" ? account.service + " · 同步已暂停，请在桌面端开启同步。"
        : account.service + " · 同步已开启";
  const query = filter.trim().toLowerCase();
  const triggers = draft?.triggers.filter(item =>
    [item.title, item.message, item.action].some(text => text.toLowerCase().includes(query))) ?? [];

  return <section className="account-workspace" aria-label="账号与同步" data-account-unsaved={dirty || undefined}>
    <div className="account-scroll"><div className="account-content">
      <header className="account-head">
        <span className="account-avatar"><Glyph name="cloud" size={25}/></span>
        <div className="account-identity">
          <h2><bdi>{title}</bdi></h2>
          {description && <p>{description}</p>}
        </div>
        <div className="account-actions">
          {account && account.state !== "unavailable" && <button disabled={blocked}
            className={accountKey ? "control outline" : "control primary"} onClick={() => void perform("settings")}>
            <Glyph name="sliders" size={16}/>{accountKey ? "管理账号" : "打开账号设置"}
          </button>}
          <button className="control outline" disabled={blocked || !account}
            onClick={() => accountKey ? void perform("read") : refresh()}>
            <Glyph name="refresh" size={16}/>{accountKey ? "重新读取" : "刷新"}
          </button>
        </div>
      </header>

      {accountKey && <div className="account-local">
        <div>
          <h3>本机与云端</h3>
          <p>仅核对已保存的可同步内容。场景和程序参数保留在本机。</p>
        </div>
        <button className="control outline" disabled={blocked} onClick={openBindings}>
          <Glyph name="keyboard"/>本机触发器
        </button>
        <button className="control primary" disabled={blocked} onClick={openWheels}>
          <Glyph name="wheel"/>编辑本机轮盘
        </button>
        <Progress data={progress}/>
      </div>}

      {accountKey && draft && <>
        <div className="account-heading">
          <h2>账号配置</h2>
          <p>网页和桌面端在空闲时约每 30 秒检查更新。</p>
        </div>
        <fieldset className="account-fields" disabled={blocked}>
          <section className="account-card account-theme">
            <div><h3>桌面主题</h3>{draft.theme === null && <p>尚未设置，各设备沿用本机主题。</p>}</div>
            <div role="group" aria-label="桌面主题">
              {themes.map(([theme, name, icon]) => <button key={theme} aria-pressed={draft.theme === theme}
                onClick={() => edit({ theme })}><Glyph name={icon} size={16}/>{name}</button>)}
            </div>
          </section>
          <section className="account-card">
            <h3><Glyph name="shield"/>全局触发器黑名单 <small>{names.length} / 64</small></h3>
            <p>这些程序位于前台时，暂停键盘和鼠标触发器。</p>
            <form className="account-add" onSubmit={event => {
              event.preventDefault();
              try {
                edit({ excluded: addNames(names, input) });
                setInput("");
                setError("");
              } catch (reason) {
                setError(reason instanceof Error ? reason.message : "添加失败。");
              }
            }}>
              <input aria-label="进程名" value={input} placeholder="输入进程名，可用英文分号批量添加"
                onChange={event => { setInput(event.target.value); setNote(""); }}/>
              <button className="outline control" disabled={!input.trim()}><Glyph name="plus" size={15}/>添加</button>
            </form>
            {names.length > 0 && <ul className="account-names">
              {names.map(name => <li key={name}><bdi className="truncate" title={name}>{name}</bdi>
                <button aria-label={"移除 " + name} onClick={() => edit({ excluded: names.filter(n => n !== name) })}>
                  <Glyph name="x" size={14}/>
                </button>
              </li>)}
            </ul>}
          </section>
          <section className="account-card">
            <div className="account-trigger-head">
              <h3><Glyph name="keyboard"/>基础触发器 <small>{draft.triggers.length}</small></h3>
              {draft.triggers.length > 8 && <input type="search" aria-label="筛选触发器"
                placeholder="搜索组合、动作或说明" value={filter} onChange={event => setFilter(event.target.value)}/>}
            </div>
            {!triggers.length && <p>{draft.triggers.length ? "没有匹配的触发器。" : "账号中还没有可同步的基础触发器。"}</p>}
            {triggers.map(item => <label className="account-trigger" key={item.id}>
              <span><bdi>{item.title}</bdi><small>{item.action}{item.message && " · " + item.message}</small></span>
              <input type="checkbox" role="switch" checked={item.enabled} onChange={() =>
                edit({ triggers: draft.triggers.map(t => t.id === item.id ? { ...t, enabled: !item.enabled } : t) })}/>
            </label>)}
          </section>
        </fieldset>
      </>}
    </div></div>

    {(dirty || error || note || busy) && <footer className="account-footer">
      <div role={error ? "alert" : "status"}>
        {error || (busy === "save" ? "正在保存到账号…" : busy === "read" ? "正在读取账号配置…"
          : busy === "settings" ? "正在打开账号设置…" : note || "有未保存的修改")}
      </div>
      {dirty && base && <div className="account-actions">
        <button className="control outline" disabled={blocked} onClick={() => accept(base)}>还原</button>
        <button className="control primary" disabled={blocked} onClick={() => void perform("save")}>
          <Glyph name="save" size={16}/>保存到账号
        </button>
      </div>}
    </footer>}
  </section>;
}
