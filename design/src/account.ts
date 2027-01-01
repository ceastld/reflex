export type DeviceLink = { state: "enabled" | "paused"; accountKey: string; name: string; service: string; gestureSync?: boolean; wheelSync?: boolean };
export type AccountStatus = { state: "unavailable"; error: string } | { state: "signed_out" } | DeviceLink;
export type AccountSnapshot = DeviceLink & {
  state: "enabled";
  revision: string;
  theme: "system" | "light" | "dark" | null;
  excluded: string[] | null;
  triggers: { id: string; title: string; message: string; enabled: boolean; action: string }[];
};

export async function accountRequest(payload: Record<string, unknown>): Promise<unknown> {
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
