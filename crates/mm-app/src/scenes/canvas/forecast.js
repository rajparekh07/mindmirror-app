// A demo agent's forecast card for the `canvas` scenes: rain chance as bars, the day's high as a
// line, a drawn icon per day, and a tooltip that follows the pointer or the arrow keys.
function render(s, z) {
  const W = z.width, H = z.height, dark = z.dark;
  const ink = dark ? "#f5f5f7" : "#1d1d1f", dim = dark ? "#98989d" : "#8e8e93";
  const grid = dark ? "#38383a" : "#ececf0", rain = dark ? "#5e9cff" : "#3b7ddd";
  const warm = dark ? "#f5c542" : "#d69e00", panel = dark ? "#2c2c2e" : "#ffffff";
  const L = 36, R = 36, T = 64, B = 34, w = W - L - R, h = H - T - B, n = s.days.length;
  const col = w / n, cx = i => L + col * i + col / 2;
  const ty = t => T + h - (h * (t - 8)) / 16, ry = p => T + h - (h * p) / 100;
  let o = `<svg xmlns="http://www.w3.org/2000/svg" width="${W}" height="${H}" font-family="-apple-system, Helvetica, sans-serif">`;
  o += `<text x="${L}" y="22" font-size="14" font-weight="600" fill="${ink}">Lisbon, Friday to Monday</text>`;
  o += `<circle cx="${L + 4}" cy="40" r="4" fill="${rain}"/><text x="${L + 14}" y="44" font-size="11" fill="${dim}">Chance of rain</text>`;
  o += `<circle cx="${L + 120}" cy="40" r="4" fill="${warm}"/><text x="${L + 130}" y="44" font-size="11" fill="${dim}">High °C</text>`;
  for (const p of [0, 50, 100]) {
    o += `<line x1="${L}" x2="${W - R}" y1="${ry(p)}" y2="${ry(p)}" stroke="${grid}"/>`;
    o += `<text x="${L - 6}" y="${ry(p) + 4}" font-size="10" fill="${dim}" text-anchor="end">${p}%</text>`;
  }
  for (const t of [8, 16, 24]) {
    o += `<text x="${W - R + 6}" y="${ty(t) + 4}" font-size="10" fill="${dim}">${t}°</text>`;
  }
  s.days.forEach((d, i) => {
    const bw = col * 0.42, x = cx(i) - bw / 2, top = ry(d.rain), on = i === s.hot;
    if (on) o += `<rect x="${L + col * i + 4}" y="${T - 8}" width="${col - 8}" height="${h + 8}" rx="10" fill="${rain}" opacity="0.07"/>`;
    o += `<rect x="${x}" y="${top}" width="${bw}" height="${T + h - top}" rx="6" fill="${rain}" opacity="${on ? 0.95 : 0.55}"/>`;
    o += `<text x="${cx(i)}" y="${H - 12}" font-size="11" font-weight="${on ? 600 : 400}" fill="${on ? ink : dim}" text-anchor="middle">${d.name}</text>`;
  });
  const pts = s.days.map((d, i) => `${cx(i)},${ty(d.high)}`).join(" ");
  o += `<polyline points="${pts}" fill="none" stroke="${warm}" stroke-width="2.5" stroke-linejoin="round"/>`;
  s.days.forEach((d, i) => {
    o += `<circle cx="${cx(i)}" cy="${ty(d.high)}" r="${i === s.hot ? 5 : 3.5}" fill="${i === s.hot ? warm : panel}" stroke="${warm}" stroke-width="2"/>`;
  });
  if (s.hot >= 0) {
    const d = s.days[s.hot], title = `${d.name}: ${d.high}°, ${d.rain}% rain`, th = 58;
    const tw = Math.max(title.length * 7.4, d.tip.length * 6.6) + 60;
    const tx = Math.min(Math.max(cx(s.hot) - tw / 2, 4), W - tw - 4), tyy = Math.max(ty(d.high) - th - 14, 52);
    o += `<rect x="${tx}" y="${tyy}" width="${tw}" height="${th}" rx="10" fill="${panel}" stroke="${grid}"/>`;
    o += icon(d.sky, tx + 22, tyy + 29, warm, dim, rain);
    o += `<text x="${tx + 44}" y="${tyy + 22}" font-size="12" font-weight="600" fill="${ink}">${title}</text>`;
    o += `<text x="${tx + 44}" y="${tyy + 40}" font-size="11" fill="${dim}">${d.tip}</text>`;
  }
  return o + "</svg>";
}
function icon(sky, x, y, sun, cloud, drop) {
  let g = "";
  if (sky !== "rain") {
    g += `<circle cx="${x}" cy="${y - 3}" r="7" fill="${sun}"/>`;
    for (let a = 0; a < 8; a++) {
      const c = Math.cos(a * Math.PI / 4), sn = Math.sin(a * Math.PI / 4);
      g += `<line x1="${x + c * 10}" y1="${y - 3 + sn * 10}" x2="${x + c * 13}" y2="${y - 3 + sn * 13}" stroke="${sun}" stroke-width="2" stroke-linecap="round"/>`;
    }
  }
  if (sky !== "sun") {
    g += `<ellipse cx="${x + 2}" cy="${y + 4}" rx="11" ry="7" fill="${cloud}" opacity="0.85"/>`;
    g += `<circle cx="${x - 3}" cy="${y}" r="6" fill="${cloud}" opacity="0.85"/>`;
  }
  if (sky === "rain") {
    for (let k = -1; k <= 1; k++) g += `<line x1="${x + k * 6}" y1="${y + 13}" x2="${x + k * 6 - 2}" y2="${y + 18}" stroke="${drop}" stroke-width="2" stroke-linecap="round"/>`;
  }
  return g;
}
function onEvent(s, e) {
  const L = 36, R = 36, n = s.days.length;
  const i = e.x === undefined ? -1 : Math.floor(((e.x - L) / (e.width - L - R)) * n);
  const at = i >= 0 && i < n ? i : -1;
  if (e.type === "move" || e.type === "down") { s.hot = at; return s; }
  if (e.type === "leave") { s.hot = -1; return s; }
  if (e.type === "key" && (e.key === "ArrowLeft" || e.key === "ArrowRight")) {
    s.hot = Math.max(0, Math.min(n - 1, (s.hot < 0 ? 0 : s.hot) + (e.key === "ArrowRight" ? 1 : -1)));
    return s;
  }
  const pick = e.type === "up" ? at : (e.type === "key" && e.key === "Enter" ? s.hot : -1);
  if (pick >= 0) send("planDay", { day: s.days[pick].name });
}
