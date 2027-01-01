export type DeviceLink = { state: "enabled" | "paused"; accountKey: string; name: string; service: string; gestureSync?: boolean; wheelSync?: boolean };
export type AccountStatus = { state: "unavailable"; error: string } | { state: "signed_out" } | DeviceLink;
export type AccountSnapshot = DeviceLink & {
  state: "enabled";
  revision: string;
  theme: "system" | "light" | "dark" | null;
  excluded: string[] | null;
  triggers: { id: string; title: string; message: string; enabled: boolean; action: string }[];
};

export const syncLabels = {
  synced: "已与云端一致",
  upload: "本机待上传",
  download: "云端待下载",
  merge: "两端待合并",
  conflict: "有冲突待处理",
  pending: "等待同步确认",
  review: "待确认本机方案",
  unsupported: "服务暂不支持",
  error: "核对失败",
  off: "未开启",
};

export type SyncProgress = Record<"basic" | "gestures" | "wheels", keyof typeof syncLabels>;

export function syncProgress(value: unknown, key: string): SyncProgress {
  const data = value as SyncProgress & { accountKey: string };
  if (!key || data?.accountKey !== key || ![data.basic, data.gestures, data.wheels].every(state =>
    typeof state === "string" && Object.hasOwn(syncLabels, state))) {
    throw new Error("无法核对本机同步状态。");
  }
  return { basic: data.basic, gestures: data.gestures, wheels: data.wheels };
}

// 本机读写共用桌面端的非阻塞账号锁。跨页排队，核对时仍可编辑和提交。
// 只在真正发送前检查页面是否还需要这次请求。已发送的请求不取消、不重试。
let queue = Promise.resolve();
export function accountRequest(payload: Record<string, unknown>, active?: () => boolean): Promise<unknown> {
  if (payload.op === "status" || payload.op === "settings") return postAccount(payload);
  const result = queue.then(() => {
    if (active && !active()) throw new Error("已离开当前账号页面。");
    return postAccount(payload);
  });
  queue = result.then(() => {}, () => {});
  return result;
}

async function postAccount(payload: Record<string, unknown>): Promise<unknown> {
  if (window.self !== window.top) throw new Error("请在独立浏览器标签页中打开账号。");
  const res = await fetch("/__reflex/account", {
    method: "POST", cache: "no-store", credentials: "omit", redirect: "error",
    headers: { "Content-Type": "application/json" }, body: JSON.stringify(payload),
    signal: AbortSignal.timeout(38_000),
  }).catch(() => { throw new Error("无法连接本机 Reflex，请检查应用和网页服务。"); });
  const result = await res.json().catch(() => null);
  if (typeof result?.error === "string") throw new Error(result.error);
  if (!res.ok || !result || typeof result !== "object") throw new Error("当前网页环境无法连接账号，请使用本机开发服务。");
  return result;
}
