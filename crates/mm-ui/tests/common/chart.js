function render(s, z) {
  const W = z.width, H = z.height, dark = z.dark;
  const ink = dark ? "#f5f5f7" : "#1d1d1f", dim = dark ? "#98989d" : "#8e8e93";
  const grid = dark ? "#3a3a3c" : "#e5e5ea", acc = dark ? "#f5c542" : "#d69e00";
  const L = 44, R = 16, T = 36, B = 30, w = W - L - R, h = H - T - B;
  const max = Math.ceil(Math.max(...s.v) / 500) * 500;
  const x = i => L + (w * i) / (s.v.length - 1), y = v => T + h - (h * v) / max;
  let o = `<svg xmlns="http://www.w3.org/2000/svg" width="${W}" height="${H}" font-family="-apple-system, Helvetica, sans-serif">`;
  o += `<defs><linearGradient id="g" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="${acc}" stop-opacity="0.35"/><stop offset="1" stop-color="${acc}" stop-opacity="0"/></linearGradient></defs>`;
  o += `<text x="${L}" y="20" font-size="13" font-weight="600" fill="${ink}">Words written this week</text>`;
  const total = s.v.reduce((a, b) => a + b, 0);
  o += `<text x="${W - R}" y="20" font-size="12" fill="${dim}" text-anchor="end">${String(total).replace(/\B(?=(\d{3})+(?!\d))/g, ",")} total</text>`;
  for (let k = 0; k <= max; k += 500) {
    o += `<line x1="${L}" x2="${W - R}" y1="${y(k)}" y2="${y(k)}" stroke="${grid}" stroke-width="1"/>`;
    o += `<text x="${L - 8}" y="${y(k) + 4}" font-size="10" fill="${dim}" text-anchor="end">${k}</text>`;
  }
  const pts = s.v.map((v, i) => `${x(i)},${y(v)}`).join(" ");
  o += `<polygon points="${L},${T + h} ${pts} ${W - R},${T + h}" fill="url(#g)"/>`;
  o += `<polyline points="${pts}" fill="none" stroke="${acc}" stroke-width="2.5" stroke-linejoin="round" stroke-linecap="round"/>`;
  s.d.forEach((d, i) => {
    o += `<text x="${x(i)}" y="${H - 10}" font-size="10" fill="${i === s.hot ? ink : dim}" text-anchor="middle">${d}</text>`;
    o += `<circle cx="${x(i)}" cy="${y(s.v[i])}" r="${i === s.hot ? 5 : 3}" fill="${i === s.hot ? acc : (dark ? "#1c1c1e" : "#fff")}" stroke="${acc}" stroke-width="2"/>`;
  });
  if (s.hot >= 0) {
    const hx = x(s.hot), hy = y(s.v[s.hot]);
    o += `<line x1="${hx}" x2="${hx}" y1="${T}" y2="${T + h}" stroke="${acc}" stroke-dasharray="3 3" stroke-width="1"/>`;
    const label = `${s.d[s.hot]}: ${s.v[s.hot]} words`, bw = label.length * 6.6 + 16;
    const bx = Math.min(Math.max(hx - bw / 2, L), W - R - bw), by = hy - 36 < T ? hy + 12 : hy - 36;
    o += `<rect x="${bx}" y="${by}" width="${bw}" height="24" rx="6" fill="${dark ? "#2c2c2e" : "#ffffff"}" stroke="${grid}"/>`;
    o += `<text x="${bx + bw / 2}" y="${by + 16}" font-size="11" font-weight="600" fill="${ink}" text-anchor="middle">${label}</text>`;
  }
  return o + "</svg>";
}
function onEvent(s, e) {
  const L = 44, R = 16, w = e.width - L - R;
  const near = e.x === undefined ? -1 : Math.round(((e.x - L) / w) * (s.v.length - 1));
  const i = near >= 0 && near < s.v.length ? near : -1;
  if (e.type === "move") { s.hot = i; return s; }
  if (e.type === "leave") { s.hot = -1; return s; }
  if (e.type === "down") { s.hot = i; return s; }
  if (e.type === "key" && (e.key === "ArrowLeft" || e.key === "ArrowRight")) {
    const n = s.hot < 0 ? 0 : s.hot + (e.key === "ArrowRight" ? 1 : -1);
    s.hot = Math.max(0, Math.min(s.v.length - 1, n)); return s;
  }
  if ((e.type === "up" && i >= 0) || (e.type === "key" && e.key === "Enter" && s.hot >= 0)) {
    const at = e.type === "up" ? i : s.hot;
    send("openDay", { day: s.d[at], words: s.v[at] });
  }
}
