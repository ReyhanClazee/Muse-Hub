// Satu set ikon SVG Muse Hub (gaya garis 24x24, stroke currentColor).
// Semua ikon UI dari sini — tidak ada ikon emoji di aplikasi.
const P: Record<string, string> = {
  home: '<path d="m3 10.5 9-7.5 9 7.5"/><path d="M5 9.5V21h14V9.5"/><path d="M9.5 21v-6h5v6"/>',
  user: '<circle cx="12" cy="8" r="4"/><path d="M4.5 21c.8-3.8 3.9-5.5 7.5-5.5s6.7 1.7 7.5 5.5"/>',
  users: '<circle cx="9" cy="8.5" r="3.5"/><path d="M2.5 20c.7-3.3 3.3-4.8 6.5-4.8s5.8 1.5 6.5 4.8"/><path d="M16 5.4a3.5 3.5 0 0 1 0 6.2M18.6 15.5c1.6.7 2.6 2.1 2.9 4.5"/>',
  message: '<path d="M21 11.5a8.5 8.5 0 0 1-8.5 8.5c-1.5 0-3-.4-4.2-1.1L3 20l1.1-5.3A8.5 8.5 0 1 1 21 11.5Z"/>',
  list: '<path d="M8.5 6h12M8.5 12h12M8.5 18h12"/><path d="M3.8 6h.01M3.8 12h.01M3.8 18h.01"/>',
  gear: '<circle cx="12" cy="12" r="3.2"/><path d="M19.4 15a1.7 1.7 0 0 0 .34 1.87l.06.06a2 2 0 1 1-2.83 2.83l-.06-.06A1.7 1.7 0 0 0 15 19.4a1.7 1.7 0 0 0-1 1.55V21a2 2 0 1 1-4 0v-.09A1.7 1.7 0 0 0 9 19.4a1.7 1.7 0 0 0-1.87.34l-.06.06a2 2 0 1 1-2.83-2.83l.06-.06A1.7 1.7 0 0 0 4.6 15a1.7 1.7 0 0 0-1.55-1H3a2 2 0 1 1 0-4h.09A1.7 1.7 0 0 0 4.6 9a1.7 1.7 0 0 0-.34-1.87l-.06-.06a2 2 0 1 1 2.83-2.83l.06.06A1.7 1.7 0 0 0 9 4.6a1.7 1.7 0 0 0 1-1.55V3a2 2 0 1 1 4 0v.09c0 .68.4 1.3 1 1.51.6.22 1.3.1 1.87-.34l.06-.06a2 2 0 1 1 2.83 2.83l-.06.06A1.7 1.7 0 0 0 19.4 9c.22.6.83 1 1.51 1H21a2 2 0 1 1 0 4h-.09c-.68 0-1.3.4-1.51 1Z"/>',
  globe: '<circle cx="12" cy="12" r="9"/><path d="M3 12h18M12 3a13.5 13.5 0 0 1 0 18 13.5 13.5 0 0 1 0-18Z"/>',
  moon: '<path d="M20.5 14.5A8.5 8.5 0 1 1 9.5 3.5a7 7 0 0 0 11 11Z"/>',
  sun: '<circle cx="12" cy="12" r="4"/><path d="M12 2.5v2M12 19.5v2M4.6 4.6l1.4 1.4M18 18l1.4 1.4M2.5 12h2M19.5 12h2M4.6 19.4 6 18M18 6l1.4-1.4"/>',
  phone: '<rect x="7" y="2.5" width="10" height="19" rx="2.5"/><path d="M11 18.5h2"/>',
  bell: '<path d="M18 16.5v-5a6 6 0 1 0-12 0v5l-1.7 3h15.4Z"/><path d="M10 21a2.2 2.2 0 0 0 4 0"/>',
  lock: '<rect x="4.5" y="10.5" width="15" height="10" rx="2.5"/><path d="M8 10.5V7.5a4 4 0 0 1 8 0v3"/><circle cx="12" cy="15.5" r="1.4"/>',
  key: '<circle cx="8" cy="15.5" r="4.5"/><path d="m11.2 12.3 8.3-8.3M16.5 7.5l3 3M13.8 10.2l2.2 2.2"/>',
  fingerprint: '<path d="M5.5 10.5a7 7 0 0 1 13 0c0 2.5-.3 5-1 7.5M8.6 8.2A4.5 4.5 0 0 1 16.5 12c0 2.8-.4 5.6-1.2 8.2M12 11v3.5c0 2-.2 4-.7 5.9M5 14.5c.1 2 .5 3.9 1.2 5.7"/>',
  backup: '<path d="M7 18.5a4.5 4.5 0 0 1-.4-9A6 6 0 0 1 18.3 11 3.8 3.8 0 0 1 17.5 18.5Z"/><path d="M12 12v7M9.2 15.8 12 13l2.8 2.8"/>',
  shield: '<path d="M12 3 5 5.8v5.4c0 4.6 3 7.7 7 9.3 4-1.6 7-4.7 7-9.3V5.8Z"/><path d="m9 11.8 2.2 2.2L15.4 9.6"/>',
  info: '<circle cx="12" cy="12" r="9"/><path d="M12 11v5.5M12 7.6h.01"/>',
  search: '<circle cx="11" cy="11" r="7"/><path d="m20.5 20.5-4.8-4.8"/>',
  camera: '<path d="M4 8h2.6l1.8-2.5h7.2L17.4 8H20a1.5 1.5 0 0 1 1.5 1.5V18A1.5 1.5 0 0 1 20 19.5H4A1.5 1.5 0 0 1 2.5 18V9.5A1.5 1.5 0 0 1 4 8Z"/><circle cx="12" cy="13.5" r="3.5"/>',
  image: '<rect x="3" y="4.5" width="18" height="15" rx="2.5"/><circle cx="8.8" cy="9.5" r="1.6"/><path d="m4.5 17.5 4.7-4.7 3.3 3.3 3-3 4 4"/>',
  file: '<path d="M14 3H7a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2V8Z"/><path d="M14 3v5h5"/>',
  paperclip: '<path d="m20.5 11.5-8.6 8.6a5.2 5.2 0 0 1-7.4-7.4l8.5-8.5a3.5 3.5 0 0 1 4.9 4.9l-8.4 8.5a1.75 1.75 0 0 1-2.5-2.5l7.6-7.6"/>',
  send: '<path d="M21 3 10.2 13.8M21 3l-6.8 18-3.9-7.2L3 9.9Z"/>',
  back: '<path d="M19.5 12h-15M10.5 5.5 4 12l6.5 6.5"/>',
  refresh: '<path d="M20.5 12a8.5 8.5 0 1 1-2.5-6"/><path d="M20.8 3.5v4.7h-4.7"/>',
  chevron: '<path d="m9.5 5 7 7-7 7"/>',
  x: '<path d="M6 6l12 12M18 6 6 18"/>',
  check: '<path d="m4.5 12.5 5 5 10-11"/>',
  checkcheck: '<path d="m2.5 13 4.2 4.2L15 8.5M10.5 16.2l1 1L20 8.5"/>',
  clock: '<circle cx="12" cy="12" r="9"/><path d="M12 7v5l3.5 2"/>',
  alert: '<path d="M12 3.8 2.8 20h18.4Z"/><path d="M12 9.5V14M12 17h.01"/>',
  wifioff: '<path d="m3 3 18 18"/><path d="M8.5 16.5a5 5 0 0 1 7 0M5.6 13a9.5 9.5 0 0 1 3.2-2.2M12 20h.01M18.4 13a9.5 9.5 0 0 0-3-2.1"/>',
  pencil: '<path d="M16.8 4.2a2.3 2.3 0 0 1 3.2 3.2L8.5 19l-4.2 1.2L5.5 16Z"/><path d="m14.5 6.5 3 3"/>',
  plus: '<path d="M12 5v14M5 12h14"/>',
  dots: '<circle cx="12" cy="5.5" r="1.1" fill="currentColor" stroke="none"/><circle cx="12" cy="12" r="1.1" fill="currentColor" stroke="none"/><circle cx="12" cy="18.5" r="1.1" fill="currentColor" stroke="none"/>',
  backspace: '<path d="M9.5 5H20a1.5 1.5 0 0 1 1.5 1.5v11A1.5 1.5 0 0 1 20 19H9.5L3 12Z"/><path d="m12 9.5 5 5M17 9.5l-5 5"/>',
  chart: '<path d="M4 20.5h16.5"/><path d="M7.5 20.5v-6M12 20.5V9M16.5 20.5v-9"/>',
  monitor: '<rect x="3" y="4.5" width="18" height="12" rx="2"/><path d="M9 20.5h6M12 16.5v4"/>',
  heart: '<path d="M12 20.3S4 15.2 4 9.6A4.4 4.4 0 0 1 12 7a4.4 4.4 0 0 1 8 2.6c0 5.6-8 10.7-8 10.7Z"/>',
  megaphone: '<path d="m3 11 14-6v14L3 13Z"/><path d="M7 13v6a2 2 0 0 0 4 0v-4.5"/>',
  grid: '<rect x="4" y="4" width="7" height="7" rx="2"/><rect x="13" y="4" width="7" height="7" rx="2"/><rect x="4" y="13" width="7" height="7" rx="2"/><rect x="13" y="13" width="7" height="7" rx="2"/>',
  mic: '<rect x="9" y="3" width="6" height="11" rx="3"/><path d="M5.5 11.5a6.5 6.5 0 0 0 13 0M12 18v3"/>',
  paw: '<circle cx="7" cy="8" r="1.8"/><circle cx="12" cy="6" r="1.8"/><circle cx="17" cy="8" r="1.8"/><path d="M12 11c3.2 0 5.5 2.4 5.5 5 0 1.8-1.4 3-3.2 3-1 0-1.5-.4-2.3-.4s-1.3.4-2.3.4c-1.8 0-3.2-1.2-3.2-3 0-2.6 2.3-5 5.5-5Z"/>',
  cloud: '<path d="M7 18.5a4.5 4.5 0 0 1-.4-9A6 6 0 0 1 18.3 11 3.8 3.8 0 0 1 17.5 18.5Z"/>',
};

export type IconName = keyof typeof P;

export const ico = (name: IconName, cls = ""): string =>
  `<svg class="ico-svg ${cls}" viewBox="0 0 24 24" fill="none" stroke="currentColor" ` +
  `stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true" ` +
  `focusable="false">${P[name]}</svg>`;
