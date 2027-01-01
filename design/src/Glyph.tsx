// 工作台的线性图标，使用当前文字颜色，和轮盘标签一起缩放。
const paths = {
  eye: "M2 12Q12 -4 22 12Q12 28 2 12ZM15.3 12a3.3 3.3 0 1 1-6.6 0 3.3 3.3 0 1 1 6.6 0Z",
  wheel: "M22 12a10 10 0 1 1-20 0 10 10 0 0 1 20 0Zm-7 0a3 3 0 1 1-6 0 3 3 0 0 1 6 0ZM12 2v7m0 6v7M2 12h7m6 0h7M5 5l4.9 4.9m4.2 4.2L19 19M5 19l4.9-4.9m4.2-4.2L19 5",
  gesture: "M4 18c0-8 13-8 13-13 0-4-9-1-9 7 0 4 3 8 7 8 3 0 5-2 6-6m-5 2 5-2 1 5",
  keyboard: "M4 5h16q2 0 2 2v10q0 2-2 2H4q-2 0-2-2V7q0-2 2-2ZM6 9h.1M10 9h.1M14 9h.1M18 9h.1M6 12h.1M10 12h.1M14 12h.1M18 12h.1M8 15.5h8",
  shield: "M12 2 3.8 5.2V11c0 4.9 3.7 9 8.2 11 4.5-2 8.2-6.1 8.2-11V5.2L12 2Zm-3.2 10h6.4",
  grid: "M3 3h7v7H3zM14 3h7v7h-7zM3 14h7v7H3zM14 14h7v7h-7z",
  search: "M17.5 10.5a7 7 0 1 1-14 0 7 7 0 0 1 14 0Zm-2 5 5.5 5.5",
  plus: "M12 5v14M5 12h14", minus: "M5 12h14", x: "m6 6 12 12M18 6 6 18",
  check: "m5 12 4.5 4.5L20 6.5", next: "m9 6 6 6-6 6", down: "m6 9 6 6 6-6",
  back: "M20 12H4m7-7-7 7 7 7", forward: "M4 12h16m-7-7 7 7-7 7",
  refresh: "M20.7 10A9 9 0 1 0 20 16M21 4v6h-6",
  tab: "M5 4h14q2 0 2 2v12q0 2-2 2H5q-2 0-2-2V6q0-2 2-2ZM3 8h18m-9 3v6m-3-3h6",
  closeTab: "M5 4h14q2 0 2 2v12q0 2-2 2H5q-2 0-2-2V6q0-2 2-2ZM3 8h18m-11 4 4 4m0-4-4 4",
  reopen: "M3 10a9 9 0 1 1 .9 6M3 4v6h6M12 8v5l3 1.5",
  copy: "M11 9h8q2 0 2 2v8q0 2-2 2h-8q-2 0-2-2v-8q0-2 2-2Zm4-4q0-2-2-2H5q-2 0-2 2v8q0 2 2 2",
  paste: "M9 5H6q-2 0-2 2v13q0 1 2 1h12q2 0 2-2V7q0-2-2-2h-3M9 3h6v4H9zM9 12h6m-6 4h5",
  scissors: "M9 6a3 3 0 1 1-6 0 3 3 0 1 1 6 0ZM9 18a3 3 0 1 1-6 0 3 3 0 1 1 6 0ZM8.5 8l12 12M8.5 16l12-12",
  star: "m12 2 3 6.6 7 .9-5.2 5 1.3 7.5-6.1-3.6L5.9 22l1.3-7.5-5.2-5 7-.9 3-6.6Z",
  folder: "M3 18V6q0-2 2-2h5l2 3h7q2 0 2 2v9q0 2-2 2H5q-2 0-2-2ZM3 10h18",
  link: "m10 13 4-4m-5.5 1.5L6 13a4 4 0 0 0 5.7 5.7l2.4-2.4M10 7.7l2.4-2.4A4 4 0 0 1 18 11l-2.5 2.5",
  window: "M4 3h16q2 0 2 2v14q0 2-2 2H4q-2 0-2-2V5q0-2 2-2ZM2 8h20M6 5.5h.1M9 5.5h.1",
  clip: "m8 12 7-7a4 4 0 0 1 5.6 5.6l-9.8 9.8a6 6 0 0 1-8.5-8.5l9.5-9.5M6 14l9-9M6 14a2.5 2.5 0 0 0 3.5 3.5L18 9",
  undo: "M4 10h10a6 6 0 0 1 0 12h-4M4 10l6-6m-6 6 6 6",
  redo: "M20 10H10a6 6 0 0 0 0 12h4M20 10l-6-6m6 6-6 6",
  play: "M6 4.4c0-1.2.9-1.7 2-1.1l12 7.5c1 .6 1 1.8 0 2.4L8 20.7c-1.1.6-2 .1-2-1.1Z",
  download: "M12 3v12m-5-5 5 5 5-5M4 15v4q0 2 2 2h12q2 0 2-2v-4",
  upload: "M12 15V3m-5 5 5-5 5 5M4 15v4q0 2 2 2h12q2 0 2-2v-4",
  sliders: "M3 7h4m4 0h10M3 17h10m4 0h4M11 7a2 2 0 1 1-4 0 2 2 0 0 1 4 0Zm6 10a2 2 0 1 1-4 0 2 2 0 0 1 4 0Z",
  sun: "M17 12a5 5 0 1 1-10 0 5 5 0 0 1 10 0ZM12 2v2m0 16v2M2 12h2m16 0h2M5 5l1.5 1.5m11 11L19 19M5 19l1.5-1.5m11-11L19 5",
  moon: "M20.5 15.5A9 9 0 0 1 8.5 3.5 9 9 0 1 0 20.5 15.5Z",
  fit: "M9 4H4v5m11-5h5v5M4 15v5h5m6 0h5v-5",
  pencil: "m4 15 12-12a1.4 1.4 0 0 1 2 0l3 3a1.4 1.4 0 0 1 0 2L9 20l-6 1Z M14 5l5 5",
  trash: "M3 6h18M9 6V3h6v3M5 6l1 14q0 1 2 1h8q2 0 2-1l1-14m-8 4v7m4-7v7",
  menu: "M4 6h16M4 12h16M4 18h16", more: "M5 12h.2M12 12h.2M19 12h.2",
  cursor: "M5 3l15 8-7 2-3 7L5 3Z", mouse: "M5 9a7 7 0 0 1 14 0v6a7 7 0 0 1-14 0ZM12 2v8",
  layers: "m12 3 10 5-10 5L2 8l10-5Zm-10 9 10 5 10-5M2 16l10 5 10-5",
  files: "M9 4h7l5 5v11q0 1-1 1H9q-1 0-1-1V5q0-1 1-1ZM4 16H3V3h9M15 4v6h6",
  cloud: "M6 18a5 5 0 1 1 0-10 7 7 0 0 1 13 1 4.5 4.5 0 1 1 0 9M9 14l2 2 4-5",
  save: "M4 3h13l4 4v13q0 1-1 1H4q-1 0-1-1V4q0-1 1-1ZM7 3v6h9V3M7 21v-8h10v8",
  reset: "M4 5v6h6M4 11a8.5 8.5 0 1 1 .3 5",
  home: "m2 11 10-8 10 8m-17-2v11h5v-6h4v6h5V9",
  exit: "M5 5h6V3H4Q3 3 3 4v16q0 1 1 1h7m-2-9h12m-5-5 5 5-5 5",
};
export type GlyphName = keyof typeof paths;

export function Glyph({ name, size = 18 }: { name: GlyphName; size?: number }) {
  return <svg width={size} height={size} viewBox="0 0 24 24" stroke="currentColor"
    strokeWidth={name === "more" ? 3 : 1.75} fill="none"
    strokeLinecap="round" strokeLinejoin="round" aria-hidden="true"><path d={paths[name]} /></svg>;
}
