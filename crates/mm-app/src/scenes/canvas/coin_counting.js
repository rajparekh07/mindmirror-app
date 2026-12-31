// The coin of coin.js after "count how many heads and tails".
function render(s, z) {
  const cx = z.width / 2, ink = z.dark ? '#f2e6bf' : '#5c4715';
  const face = z.dark ? '#4a3a1a' : '#f3e3b0', edge = z.dark ? '#c9a45a' : '#a8822f';
  return `<svg xmlns="http://www.w3.org/2000/svg" width="${z.width}" height="${z.height}">
<circle cx="${cx}" cy="56" r="46" fill="${face}" stroke="${edge}" stroke-width="3"/>
<circle cx="${cx}" cy="56" r="38" fill="none" stroke="${edge}" stroke-width="1"/>
<text x="${cx}" y="62" text-anchor="middle" font-size="18" font-weight="600" fill="${ink}">${s.side || '—'}</text>
<rect x="${cx - 70}" y="118" width="140" height="36" rx="8" fill="${edge}"/>
<text x="${cx}" y="141" text-anchor="middle" font-size="14" font-weight="600" fill="${z.dark ? '#1d1d1f' : '#ffffff'}">Flip coin</text>
<text x="${cx}" y="182" text-anchor="middle" font-size="14" fill="${ink}">Heads ${s.heads} · Tails ${s.tails}</text>
</svg>`;
}
function onEvent(s, e) {
  if (e.type !== 'up' || e.y < 118 || e.y > 154 || Math.abs(e.x - e.width / 2) > 70) return s;
  s.side = Math.random() < 0.5 ? 'Heads' : 'Tails';
  if (s.side === 'Heads') s.heads += 1; else s.tails += 1;
  return s;
}
