import { useId, useRef, useState, type KeyboardEvent, type PointerEvent } from "react";
import { Glyph, type GlyphName } from "./Glyph";
import "./desktopDial.css";

export type Place = { ring: number; sector: number };
export type DialRing = {
  ring: number;
  sectors: number;
  halfStep: boolean;
  slots: (null | { label: string; icon: GlyphName; overlay?: boolean; inherited?: boolean })[];
};
type Props = {
  rings: DialRing[];
  selected: Place;
  caption: string;
  onSelect: (place: Place) => void;
  onSwap: (a: Place, b: Place) => void;
  onAssign: (place: Place, id: string) => void;
};

const actionType = "application/x-reflex-action";
const tau = Math.PI * 2;
const same = (a: Place | null, b: Place) => a?.ring === b.ring && a.sector === b.sector;
const offset = (r: DialRing) => r.halfStep ? 0.5 : 0;
const turn = (r: DialRing, sector: number) => (sector + offset(r)) / r.sectors;
const sectorAt = (r: DialRing, angle: number) =>
  Math.floor((angle + 1) * r.sectors - offset(r) + 0.5) % r.sectors;

// 与桌面编辑器相同，零号格朝上，半步沿顺时针偏移。轮廓只画一次，再转到各格。
function wedge(inner: number, outer: number, sectors: number) {
  if (sectors === 1) {
    const circle = (r: number) => "M0 " + -r + "a" + r + " " + r + " 0 1 1 0 " + 2 * r +
      "a" + r + " " + r + " 0 1 1 0 " + -2 * r + "Z";
    return circle(outer) + circle(inner);
  }
  const p = (r: number, side: number, inset = 0) => {
    const angle = side * (Math.PI / sectors - (1.5 + inset) / r);
    return [Math.sin(angle) * r, -Math.cos(angle) * r];
  };
  const round = 5;
  return [
    "M", ...p(outer, -1, round), "A", outer, outer, 0, 0, 1, ...p(outer, 1, round),
    "Q", ...p(outer, 1), ...p(outer - round, 1),
    "L", ...p(inner + round, 1), "Q", ...p(inner, 1), ...p(inner, 1, round),
    "A", inner, inner, 0, 0, 0, ...p(inner, -1, round),
    "Q", ...p(inner, -1), ...p(inner + round, -1),
    "L", ...p(outer - round, -1), "Q", ...p(outer, -1), ...p(outer, -1, round), "Z",
  ].join(" ");
}

type Press = { id: number; from: Place; x: number; y: number; moved: boolean };

export function DesktopDial({ rings, selected, caption, onSelect, onSwap, onAssign }: Props) {
  const svg = useRef<SVGSVGElement>(null);
  const press = useRef<Press | null>(null);
  const [target, setTarget] = useState<Place | null>(null);
  const [moving, setMoving] = useState<Place | null>(null);
  const help = useId();
  const ordered = [...rings].sort((a, b) => a.ring - b.ring);
  const count = ordered[ordered.length - 1].ring + 1;
  const hub = [0, 106, 78, 60][count], rim = 294;
  const band = (rim - hub) / count;
  const focus = rings.some(r => r.ring === selected.ring && selected.sector >= 0 && selected.sector < r.sectors)
    ? selected : { ring: ordered[0].ring, sector: 0 };

  function hit({ clientX, clientY }: { clientX: number; clientY: number }): Place | null {
    const rect = svg.current!.getBoundingClientRect();
    const unit = Math.min(rect.width, rect.height) / 600;
    const x = (clientX - rect.left - rect.width / 2) / unit;
    const y = (clientY - rect.top - rect.height / 2) / unit;
    const ring = Math.floor((Math.hypot(x, y) - hub) / band);
    const row = rings.find(r => r.ring === ring);
    return row ? { ring, sector: sectorAt(row, Math.atan2(x, -y) / tau) } : null;
  }

  function highlight(to: Place | null) {
    setTarget(previous => to && same(previous, to) ? previous : to);
  }

  function cancel() {
    const id = press.current?.id;
    press.current = null;
    setMoving(null);
    setTarget(null);
    if (id !== undefined && svg.current?.hasPointerCapture(id)) svg.current.releasePointerCapture(id);
  }

  function begin(event: PointerEvent<SVGGElement>, from: Place) {
    if (press.current || !event.isPrimary || event.button !== 0) return;
    event.preventDefault();
    event.currentTarget.focus({ preventScroll: true });
    svg.current!.setPointerCapture(event.pointerId);
    press.current = { id: event.pointerId, from, x: event.clientX, y: event.clientY, moved: false };
  }

  function track(event: PointerEvent<SVGSVGElement>) {
    const start = press.current;
    if (!start || start.id !== event.pointerId) return;
    start.moved ||= Math.hypot(start.x - event.clientX, start.y - event.clientY) >= 5;
    const to = hit(event);
    if (event.type === "pointerup") {
      cancel();
      if (!to) return;
      if (!start.moved) onSelect(start.from);
      else if (!same(to, start.from)) onSwap(start.from, to);
    } else if (start.moved) {
      setMoving(start.from);
      highlight(to);
    }
  }

  function navigate(event: KeyboardEvent<SVGGElement>, row: DialRing, place: Place) {
    if (event.key === "Escape") return cancel();
    if (event.ctrlKey || event.altKey || event.metaKey || press.current) return;
    if (event.key === "Enter" || event.key === " ") {
      event.preventDefault();
      onSelect(place);
      return;
    }
    if (!["ArrowLeft", "ArrowRight", "ArrowUp", "ArrowDown"].includes(event.key)) return;
    event.preventDefault();
    const step = event.key === "ArrowRight" || event.key === "ArrowUp" ? 1 : -1;
    const radial = event.key === "ArrowUp" || event.key === "ArrowDown";
    const next = radial ? ordered[ordered.indexOf(row) + step] : row;
    if (!next) return;
    const sector = radial ? sectorAt(next, turn(row, place.sector))
      : (place.sector + step + row.sectors) % row.sectors;
    const to = { ring: next.ring, sector };
    if (same(to, place)) return;
    if (event.shiftKey) onSwap(place, to);
    else onSelect(to);
    svg.current?.querySelector<SVGGElement>('[data-ring="' + next.ring + '"][data-sector="' + sector + '"]')
      ?.focus({ preventScroll: true });
  }

  return <div className="desktop-dial" data-bands={count}>
    <svg ref={svg} viewBox="-300 -300 600 600" className={moving ? "is-moving" : ""}
      role="group" aria-label={caption + "轮盘"} aria-describedby={help}
      onPointerMove={track} onPointerUp={track} onLostPointerCapture={cancel} onPointerCancel={cancel}
      onDragOver={event => {
        if (!event.dataTransfer.types.includes(actionType)) return;
        event.preventDefault();
        const to = hit(event);
        event.dataTransfer.dropEffect = to ? "copy" : "none";
        highlight(to);
      }}
      onDragLeave={event => {
        if (!(event.relatedTarget instanceof Node && event.currentTarget.contains(event.relatedTarget))) setTarget(null);
      }}
      onDrop={event => {
        if (!event.dataTransfer.types.includes(actionType)) return;
        event.preventDefault();
        const to = hit(event), id = event.dataTransfer.getData(actionType);
        cancel();
        if (to && id) onAssign(to, id);
      }}>
      <desc id={help}>左右键沿圈选择，上键向外，下键向内。按住 Shift 再按方向键可交换位置。</desc>
      <circle className="dial-base" r={rim + 2} />
      {ordered.map(row => {
        const inner = hub + band * row.ring, radius = inner + band / 2;
        const path = wedge(inner + 1.5, inner + band - 1.5, row.sectors);
        const space = Math.min(band, tau * radius / row.sectors);
        const size = Math.max(20, Math.min(34, space * 0.32));
        return Array.from({ length: row.sectors }, (_, sector) => {
          const place = { ring: row.ring, sector };
          const slot = row.slots[sector], chosen = same(selected, place);
          const angle = turn(row, sector) * tau;
          const x = Math.sin(angle) * radius, y = -Math.cos(angle) * radius;
          const label = slot?.label || (slot ? "未命名" : "添加动作");
          const title = "第 " + (row.ring + 1) + " 圈，第 " + (sector + 1) + " 格，" + label +
            (slot?.overlay ? "，场景覆盖" : slot?.inherited ? "，继承" : "");
          const width = Math.min(128, space - 14);
          const showLabel = slot && width >= 36;
          const top = -size / 2 - (showLabel ? 12 : 0);
          return <g key={row.ring + "-" + sector} role="button" aria-pressed={chosen} aria-label={title}
            tabIndex={same(focus, place) ? 0 : -1} data-ring={row.ring} data-sector={sector}
            className={["dial-cell", !slot && "is-empty", slot?.inherited && "is-inherited",
              same(target, place) && "is-target", same(moving, place) && "is-source"]
              .filter(Boolean).join(" ")}
            onPointerDown={e => begin(e, place)}
            onKeyDown={e => navigate(e, row, place)}
            onClick={e => { if (e.detail === 0) onSelect(place); }}>
            <title>{title}</title>
            <path d={path} transform={"rotate(" + angle * 360 / tau + ")"} fillRule="evenodd" />
            <g transform={"translate(" + x + " " + y + ")"} aria-hidden="true">
              <g transform={"translate(" + -size / 2 + " " + top + ")"}>
                <Glyph name={slot?.icon ?? "plus"} size={size} />
              </g>
              {slot?.overlay && <circle className="dial-overlay" r="4" cx={size / 2 + 4} cy={top + 1} />}
              {showLabel && <foreignObject x={-width / 2} y={top + size + 3} width={width} height="24">
                <div className="dial-label">{label}</div>
              </foreignObject>}
            </g>
          </g>;
        });
      })}
      <g className="dial-center" aria-hidden="true">
        <circle r={hub - 2} />
        <g transform="translate(-14 -27)"><Glyph name="layers" size={28} /></g>
        <foreignObject x={7 - hub} y="8" width={2 * hub - 14} height="30">
          <div className="dial-label">{caption}</div>
        </foreignObject>
      </g>
    </svg>
  </div>;
}
