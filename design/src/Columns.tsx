import { useEffect, useState, type KeyboardEvent } from "react";
import { columnLayout, type Column, type Look } from "./wheelModel";

type Drag = { column: Column; pointer: number; x: number; width: number };
type Edit = (next: Look, group?: string) => void;

function limit({min, max}: Column, value: number) {
  return Math.max(min, Math.min(max, Math.round(value)));
}

export function useColumns(look: Look, editing: boolean, change: Edit) {
  const [viewport, setViewport] = useState(window.innerWidth);
  const [drag, setDrag] = useState<Drag | null>(null);
  const layout = columnLayout(viewport, drag ? {...look, [drag.column.key]: drag.width} : look);

  useEffect(() => {
    const cancel = () => setDrag(null);
    const resize = () => { cancel(); setViewport(window.innerWidth); };
    window.addEventListener("resize", resize);
    window.addEventListener("blur", cancel);
    return () => {
      window.removeEventListener("resize", resize);
      window.removeEventListener("blur", cancel);
    };
  }, []);
  useEffect(() => { if (!editing) setDrag(null); }, [editing]);

  function divider(column: Column | null) {
    if (!editing || !column) return null;
    const { key, label, min, max, width } = column;
    const sign = key === "railWidth" ? 1 : -1;
    const active = drag?.column.key === key;
    const position = (start: Drag, x: number) => limit(start.column, start.column.width + (x - start.x) * sign);
    const reset = () => { if (look[key]) change({...look, [key]: 0}); };
    const keyboard = (e: KeyboardEvent) => {
      if (e.altKey || e.ctrlKey || e.metaKey || drag) return;
      if (e.key === "Enter") { e.preventDefault(); reset(); return; }
      const step = sign * (e.shiftKey ? 1 : 8);
      const next = e.key === "ArrowLeft" ? width - step : e.key === "ArrowRight" ? width + step
        : e.key === "Home" ? min : e.key === "End" ? max : null;
      if (next === null) return;
      e.preventDefault();
      const value = limit(column, next);
      if (value !== width) change({...look, [key]: value}, key);
    };
    return <div className={"column-divider" + (active ? " resizing" : "")}
      role="separator" tabIndex={0} aria-orientation="vertical" aria-label={label + "宽度"}
      aria-valuemin={min} aria-valuemax={max} aria-valuenow={width} aria-valuetext={width + " 像素"}
      aria-controls={key === "railWidth" ? "scene-rail" : "action-panel"}
      title={"拖动调整" + label + "，双击恢复自适应"}
      aria-description="左右键移动，按住 Shift 微调，回车恢复自适应"
      onDoubleClick={reset} onKeyDown={keyboard}
      onPointerDown={e => {
        if (drag || !e.isPrimary || e.button !== 0) return;
        e.currentTarget.setPointerCapture(e.pointerId);
        setDrag({column, pointer:e.pointerId, x:e.clientX, width});
      }}
      onPointerMove={e => {
        if (!active || drag.pointer !== e.pointerId) return;
        const next = position(drag, e.clientX);
        if (next !== drag.width) setDrag({...drag, width: next});
      }}
      onPointerUp={e => {
        if (!active || drag.pointer !== e.pointerId) return;
        const final = position(drag, e.clientX);
        setDrag(null);
        // 松开才写入方案，长拖动也只占一次撤销。
        if (final !== drag.column.width) change({...look, [key]:final});
      }}
      onLostPointerCapture={e => { if (drag?.pointer === e.pointerId) setDrag(null); }}
      onPointerCancel={e => { if (drag?.pointer === e.pointerId) setDrag(null); }}>
      <span aria-hidden="true">{width} px</span>
    </div>;
  }
  return { ...layout, divider, dragging: !!drag, cancel: () => setDrag(null) };
}

export function WidthField({ column, change }: { column: Column; change: (width: number) => void }) {
  const { min, max, width, label } = column;
  return <label>{label}
    <input key={width} type="number" aria-label={label + "宽度（像素）"} min={min} max={max}
      defaultValue={width} onFocus={e => e.currentTarget.select()}
      onKeyDown={e => {
        if (e.key === "Escape") { e.stopPropagation(); e.currentTarget.value = String(width); }
        if (e.key === "Enter" || e.key === "Escape") e.currentTarget.blur();
      }}
      onBlur={e => {
        const value = e.currentTarget.valueAsNumber;
        const next = Number.isFinite(value) ? limit(column, value) : width;
        e.currentTarget.value = String(next);
        if (next !== width) change(next);
      }}/>
  </label>;
}
