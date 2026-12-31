// A night with falling snow and a sleigh crossing it: an animating Canvas (onFrame).
// The state is the scene's own clock, so the same state always draws the same picture.
function onFrame(s, f) {
  return { t: s.t + f.dt, wind: s.wind };
}
function onEvent(s, e) {
  if (e.type === "key" && e.key === "w") return { t: s.t, wind: s.wind ? 0 : 1 };
  return undefined;
}
function flake(i, s, w, h) {
  const a = Math.sin(i * 12.9898) * 43758.5453, b = Math.sin(i * 78.233) * 12345.678;
  const fx = a - Math.floor(a), fy = b - Math.floor(b);
  const speed = 18 + fx * 30, r = 1 + fy * 2.2;
  const drift = Math.sin(s.t / 900 + i) * 12 + s.wind * s.t / 25;
  const x = ((fx * w + drift) % w + w) % w;
  const y = (fy * h + s.t * speed / 1000) % h;
  return '<circle cx="' + x.toFixed(1) + '" cy="' + y.toFixed(1) + '" r="' + r.toFixed(1) +
    '" fill="#fff" opacity="' + (0.5 + fy / 2).toFixed(2) + '"/>';
}
function render(s, size) {
  const w = size.width, h = size.height;
  const sx = ((s.t / 12) % (w + 240)) - 120, sy = h * 0.28 + Math.sin(s.t / 600) * 10;
  let snow = "";
  for (let i = 0; i < 70; i++) snow += flake(i, s, w, h);
  let houses = "";
  for (let i = 0; i < 5; i++) {
    const x = 30 + i * (w - 60) / 5, hw = (w - 60) / 5 - 18, top = h - 92 - (i % 2) * 14;
    houses += '<rect x="' + x + '" y="' + top + '" width="' + hw + '" height="' + (h - 30 - top) +
      '" rx="4" fill="#3b3363"/><polygon points="' + (x - 6) + ',' + top + ' ' + (x + hw / 2) + ',' +
      (top - 26) + ' ' + (x + hw + 6) + ',' + top + '" fill="#f1f3ff"/><rect x="' + (x + hw / 2 - 9) +
      '" y="' + (top + 18) + '" width="18" height="16" rx="2" fill="#f6c453"/>';
  }
  return '<svg xmlns="http://www.w3.org/2000/svg" width="' + w + '" height="' + h + '" viewBox="0 0 ' + w + ' ' + h + '">' +
    '<defs><linearGradient id="sky" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#0b1030"/>' +
    '<stop offset="1" stop-color="#2a2f6b"/></linearGradient></defs>' +
    '<rect width="' + w + '" height="' + h + '" fill="url(#sky)"/>' +
    '<circle cx="' + (w - 70) + '" cy="56" r="30" fill="#f8e7a1"/>' +
    '<g transform="translate(' + sx.toFixed(1) + ',' + sy.toFixed(1) + ')">' +
    '<path d="M0 18 h54 q8 0 10 -10" stroke="#e8b04a" stroke-width="3" fill="none"/>' +
    '<rect x="4" y="4" width="40" height="14" rx="6" fill="#d23b3b"/><circle cx="26" cy="0" r="6" fill="#f2d0b0"/>' +
    '<circle cx="80" cy="8" r="7" fill="#8a5a3c"/><circle cx="100" cy="6" r="7" fill="#8a5a3c"/>' +
    '<circle cx="107" cy="4" r="2.5" fill="#ff4d4d"/></g>' +
    houses +
    '<rect y="' + (h - 30) + '" width="' + w + '" height="30" fill="#eef1fb"/>' + snow +
    '<text x="16" y="28" font-size="15" font-weight="600" fill="#f6c453">Midnight snow</text></svg>';
}
