import { useEffect, useRef, useState, type PointerEvent } from "react";
import "./gestures.css";

const gestures = {
  copy: {
    name: "复制", keys: ["Ctrl", "C"], hint: "从右上向左绕，画出 C",
    path: "M108 26 C78 4 30 19 30 70 S78 136 108 114", start: [108, 26], end: [108, 114], angle: -36,
  },
  paste: {
    name: "粘贴", keys: ["Ctrl", "V"], hint: "从左上向下，再向右上画出 V",
    path: "M20 20 L70 120 L120 20", start: [20, 20], end: [120, 20], angle: -63,
  },
  backspace: {
    name: "退格", keys: ["Backspace"], hint: "先向左，再向上",
    path: "M124 97 H16 V43", start: [124, 97], end: [16, 43], angle: -90,
  },
};

type Target = keyof typeof gestures;
type Point = [number, number];
type Result = { match: Target | null; score: number; reason: string };
type Status = "ready" | "drawing" | "pending" | "offline" | "cancelled" | Result;

function Guide({ target, mini = false }: { target: Target; mini?: boolean }) {
  const { start, path, end, angle } = gestures[target];
  return (
    <svg aria-hidden="true" viewBox="0 0 140 140" className={mini ? "gl-mini" : "gl-guide"}>
      <path d={path} stroke="currentColor" fill="none" strokeWidth={mini ? 7 : 2.5}
        strokeLinecap="round" strokeLinejoin="round" strokeDasharray={mini ? undefined : "4 5"} />
      {!mini && <circle cx={start[0]} cy={start[1]} r={10} fill="currentColor" opacity=".14" />}
      <circle cx={start[0]} cy={start[1]} r={mini ? 10 : 4.5} fill="currentColor" />
      <path d="M-10 -7 L0 0 L-10 7" transform={`translate(${end}) rotate(${angle}) scale(${mini ? 1.9 : 1})`}
        stroke="currentColor" strokeWidth={mini ? 4 : 2.5} strokeLinecap="round" strokeLinejoin="round" fill="none" />
    </svg>
  );
}

interface Stroke {
  id: number;
  bounds: DOMRect;
  scale: number;
  points: Point[];
}

// 保留真实按下和抬起位置。过长的轨迹隔点抽稀，不能只截取前半笔。
function append(stroke: Stroke, event: globalThis.PointerEvent) {
  const { points, bounds, scale } = stroke;
  const x = Math.round((event.clientX - bounds.left) * scale);
  const y = Math.round((event.clientY - bounds.top) * scale);
  const last = points.at(-1);
  if (last && last[0] === x && last[1] === y) return;
  if (points.length === 2048) stroke.points = points.filter((_, i) => i % 2 === 0);
  stroke.points.push([x, y]);
}

async function recognize(points: Point[], signal: AbortSignal): Promise<Result> {
  const response = await fetch("/__reflex/gesture", {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ points }),
    signal,
  });
  if (!response.ok) throw new Error();
  const result: Result = await response.json();
  if ((result.match !== null && !Object.hasOwn(gestures, result.match)) ||
      !Number.isFinite(result.score) || result.score < 0 || result.score > 1000 ||
      typeof result.reason !== "string") throw new Error();
  return result;
}

function feedback(status: Status, target: Target) {
  switch (status) {
    case "ready": return "按住鼠标左键或用手指试画，松开查看结果";
    case "drawing": return "松开查看结果";
    case "pending": return "正在识别…";
    case "offline": return "识别服务未连接，请启动本地预览后重试";
    case "cancelled": return "已取消这笔，请重新试画";
  }
  if (!status.match) return status.reason || "未识别，请沿示范方向再试一次";
  if (status.match !== target) return `识别为「${gestures[status.match].name}」，请再试一次`;
  return `命中「${gestures[target].name}」`;
}

export function GestureLab() {
  const [target, setTarget] = useState<Target>("copy");
  const [showGuide, setShowGuide] = useState(true);
  const [status, setStatus] = useState<Status>("ready");
  const [counts, setCounts] = useState({ hits: 0, total: 0 });
  const [ink, setInk] = useState("");
  const stroke = useRef<Stroke | null>(null);
  const requests = useRef(new Set<AbortController>());
  const latest = useRef(0);

  useEffect(() => {
    const active = requests.current;
    return () => active.forEach((controller) => controller.abort());
  }, []);

  function reset(next: Target) {
    requests.current.forEach((controller) => controller.abort());
    requests.current.clear();
    stroke.current = null;
    setInk("");
    setCounts({ hits: 0, total: 0 });
    setStatus("ready");
    setTarget(next);
  }

  // 连续试画时每笔独立计数，慢返回的上一笔不能覆盖新笔的反馈。
  async function submit(points: Point[]) {
    const index = latest.current;
    const controller = new AbortController();
    const active = requests.current;
    active.add(controller);
    const timeout = window.setTimeout(() => controller.abort(), 65000);
    setStatus("pending");
    try {
      const result = await recognize(points, controller.signal);
      if (controller.signal.aborted) return;
      setCounts(({ hits, total }) => ({ hits: hits + Number(result.match === target), total: total + 1 }));
      if (latest.current === index) setStatus(result);
    } catch {
      if (active.has(controller) && latest.current === index) setStatus("offline");
    } finally {
      active.delete(controller);
      window.clearTimeout(timeout);
    }
  }

  function begin(event: PointerEvent<SVGSVGElement>) {
    if (!event.isPrimary || event.button !== 0 || stroke.current) return;
    event.currentTarget.setPointerCapture(event.pointerId);
    latest.current++;
    stroke.current = {
      id: event.pointerId,
      bounds: event.currentTarget.getBoundingClientRect(),
      scale: window.devicePixelRatio || 1,
      points: [],
    };
    setStatus("drawing");
    update(event);
  }

  function update(event: PointerEvent<SVGSVGElement>) {
    const current = stroke.current;
    if (!current || current.id !== event.pointerId) return;
    for (const sample of event.nativeEvent.getCoalescedEvents?.() ?? []) append(current, sample);
    append(current, event.nativeEvent);
    setInk(current.points.map(([x, y]) => `${x / current.scale},${y / current.scale}`).join(" "));
    if (event.type === "pointerup") {
      stroke.current = null;
      void submit(current.points);
    }
  }

  function cancel(event: PointerEvent<SVGSVGElement>) {
    if (stroke.current?.id !== event.pointerId) return;
    stroke.current = null;
    setStatus("cancelled");
    setInk("");
  }

  const result = typeof status === "object" ? status : null;
  const tone = result ? (result.match === target ? "hit" : "miss") : status;

  return (
    <div className="gesture-lab">
      <div className="gl-heading">
        <h2>练习目标</h2>
        <span>
          <svg viewBox="0 0 24 24" aria-hidden="true" className="gl-icon">
            <path d="M12 3 4 6v5q0 6 8 10 8-4 8-10V6Z M8.7 11.8l2.3 2.3 4.4-4.5" />
          </svg>
          练习不会执行快捷键
        </span>
      </div>
      <div className="gl-targets" role="group" aria-label="练习目标">
        {(Object.keys(gestures) as Target[]).map((id) => (
          <button key={id} type="button" aria-pressed={target === id}
            onClick={() => { if (id !== target) reset(id); }}>
            <Guide target={id} mini />
            <strong>{gestures[id].name}</strong>
            <span className="gl-keys">{gestures[id].keys.map((key) => <kbd key={key}>{key}</kbd>)}</span>
          </button>
        ))}
      </div>

      <section className="gl-panel" aria-label="手势画板">
        <div className="gl-tools">
          <span className="gl-count">本轮命中 <strong>{counts.hits}</strong> / {counts.total}</span>
          <button type="button" onClick={() => setShowGuide(!showGuide)}>
            <svg viewBox="0 0 24 24" aria-hidden="true" className="gl-icon">
              <path d="M2 12q10-15 20 0-10 15-20 0Z" />
              <circle cx="12" cy="12" r="3" />
              {!showGuide && <path d="M3 3l18 18" />}
            </svg>
            {showGuide ? "隐藏示范" : "显示示范"}
          </button>
          <button type="button" onClick={() => reset(target)}>
            <svg viewBox="0 0 24 24" aria-hidden="true" className="gl-icon">
              <path d="M4 5v6h6 M4.4 10a8 8 0 1 1 .7 6" />
            </svg>
            重练
          </button>
        </div>
        <div className="gl-board" data-tone={tone}>
          {showGuide && (
            <div className="gl-example">
              <Guide target={target} />
              <span style={{ visibility: ink ? "hidden" : "visible" }}>{gestures[target].hint}</span>
            </div>
          )}
          <svg className="gl-input" aria-label={`${gestures[target].name}练习区，${gestures[target].hint}`}
            onPointerDown={begin} onPointerMove={update} onPointerUp={update}
            onPointerCancel={cancel} onLostPointerCapture={cancel}>
            {ink && <polyline points={ink} fill="none" stroke="currentColor" strokeWidth="4"
              strokeLinecap="round" strokeLinejoin="round" />}
          </svg>
        </div>
        <div className="gl-feedback" role="status" data-tone={tone}>
          <svg viewBox="0 0 24 24" aria-hidden="true" className="gl-icon">
            {result ? (
              <>
                <circle cx="12" cy="12" r="9" />
                <path d={tone === "hit" ? "m8 12 3 3 5-6" : "M12 8v5m0 3v.1"} />
              </>
            ) : (
              <>
                <rect x="5" y="2" width="14" height="20" rx="7" />
                <path d="M12 6v4" />
              </>
            )}
          </svg>
          <span>{feedback(status, target)}</span>
          {result?.match && <span className="gl-score">匹配分 {result.score} / 1000</span>}
        </div>
      </section>
    </div>
  );
}
