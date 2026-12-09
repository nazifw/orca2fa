// Araç çubuğu penceresi: hesapları ve kodları yerel ana bilgisayardan alır (dışarıya hiçbir şey gitmez).
const HOST = "com.orca2fa.host";
const $ = (id) => document.getElementById(id);
const COLORS = ["#8b5cf6", "#0ea5e9", "#10b981", "#f59e0b", "#ef4444", "#ec4899", "#6366f1", "#14b8a6"];

let rows = [];          // sunucudan gelen hesaplar
let fetchedAt = 0;      // gelişin zamanı (ms)
let sel = 0;
let tabId = null;
let host = "";
let refetchTimer = null;

const native = (msg) =>
  new Promise((res) =>
    chrome.runtime.sendNativeMessage(HOST, msg, (r) => res(chrome.runtime.lastError ? { ok: false, error: "host" } : r)),
  );

const hue = (s) => COLORS[[...s].reduce((a, c) => (a * 31 + c.charCodeAt(0)) >>> 0, 7) % COLORS.length];
const fmt = (c) => (c.length === 6 ? `${c.slice(0, 3)} ${c.slice(3)}` : c.length === 8 ? `${c.slice(0, 4)} ${c.slice(4)}` : c);
const left = (r) => Math.max(0, r.remaining - (Date.now() - fetchedAt) / 1000);

function toast(t) {
  const el = $("toast");
  el.textContent = t;
  el.classList.add("on");
  clearTimeout(toast.t);
  toast.t = setTimeout(() => el.classList.remove("on"), 1400);
}

function showState(title, text, btn) {
  const s = $("state");
  s.hidden = false;
  $("list").hidden = true;
  s.replaceChildren();
  const h = document.createElement("h2");
  h.textContent = title;
  const p = document.createElement("p");
  p.textContent = text;
  s.append(h, p);
  if (btn) {
    const b = document.createElement("button");
    b.textContent = btn.label;
    b.onclick = btn.fn;
    s.append(b);
  }
}

function visibleRows() {
  const q = $("q").value.trim().toLocaleLowerCase("tr");
  return rows.filter((r) => !q || r.label.toLocaleLowerCase("tr").includes(q));
}

function render() {
  const list = $("list");
  const vis = visibleRows();
  sel = Math.min(sel, Math.max(0, vis.length - 1));
  $("state").hidden = true;
  list.hidden = false;
  list.replaceChildren();
  if (!vis.length) {
    showState("Sonuç yok", $("q").value ? "Aramanla eşleşen hesap bulunamadı." : "Henüz hesap yok. Uygulamadan içe aktar.");
    return;
  }
  vis.forEach((r, i) => {
    const row = document.createElement("div");
    row.className = "row" + (r.match ? " match" : "") + (i === sel ? " sel" : "");
    row.tabIndex = 0;
    row.setAttribute("role", "listitem");
    row.dataset.i = i;

    const badge = document.createElement("div");
    badge.className = "badge";
    badge.style.background = hue(r.issuer || r.name);
    const letter = ((r.issuer || r.name || "?")[0] || "?").toLocaleUpperCase("tr");
    badge.textContent = letter;
    if (r.domain && /^[a-z0-9.-]+$/i.test(r.domain)) {
      // Simge doğrudan sitenin kendi favicon'undan; yüklenemezse harf rozeti kalır.
      const img = new Image();
      img.alt = "";
      img.referrerPolicy = "no-referrer";
      img.onload = () => { badge.textContent = ""; badge.classList.add("icon"); badge.append(img); };
      img.src = `https://${r.domain}/favicon.ico`;
    }

    const who = document.createElement("div");
    who.className = "who";
    const b = document.createElement("b");
    b.textContent = r.issuer || r.name;
    const sp = document.createElement("span");
    sp.textContent = r.issuer ? r.name : "";
    who.append(b, sp);

    const code = document.createElement("div");
    code.className = "code";
    code.textContent = fmt(r.code);

    const ring = document.createElement("div");
    ring.className = "ring";
    ring.innerHTML =
      '<svg viewBox="0 0 28 28"><circle class="track" cx="14" cy="14" r="11"/><circle class="arc" cx="14" cy="14" r="11" stroke-dasharray="69.115" stroke-dashoffset="0"/></svg><i></i>';

    row.append(badge, who, code, ring);
    if (r.match && tabId !== null) {
      const f = document.createElement("button");
      f.className = "fill";
      f.textContent = "Sayfaya doldur";
      f.onclick = (e) => { e.stopPropagation(); fillPage(r); };
      row.append(f);
    }
    row.onclick = () => { sel = i; copy(r); };
    row._r = r;
    list.append(row);
  });
}

function tick() {
  document.querySelectorAll(".row").forEach((row) => {
    const r = row._r;
    if (!r) return;
    const t = left(r);
    const cls = t <= 5 ? "crit" : t <= 11 ? "warn" : "";
    const ring = row.querySelector(".ring");
    ring.className = "ring " + cls;
    row.querySelector(".code").className = "code " + cls;
    row.querySelector(".arc").style.strokeDashoffset = String(69.115 * (1 - t / r.period));
    row.querySelector(".ring i").textContent = String(Math.ceil(t));
  });
  requestAnimationFrame(tick);
}

function scheduleRefetch() {
  clearTimeout(refetchTimer);
  if (!rows.length) return;
  const next = Math.min(...rows.map(left));
  refetchTimer = setTimeout(load, Math.max(250, next * 1000 + 150));
}

async function load() {
  const res = await native({ op: "list", host });
  if (!res?.ok) {
    if (res?.error === "locked")
      showState("Kasa kilitli", "Ana parolanla uygulamadan kilidi aç, sonra tekrar aç.", { label: "Uygulamayı aç", fn: openApp });
    else
      showState("Uygulamaya ulaşılamıyor", "orca2fa arka planda çalışmıyor ya da kurulum eksik. Terminalde: orca2fa install");
    return;
  }
  rows = res.accounts;
  fetchedAt = Date.now();
  render();
  scheduleRefetch();
}

async function copy(r) {
  try {
    await navigator.clipboard.writeText(r.code);
    toast("Kopyalandı");
  } catch {
    toast("Kopyalanamadı");
  }
}

async function fillPage(r) {
  try {
    const res = await chrome.tabs.sendMessage(tabId, { op: "fill", code: r.code });
    if (res?.filled) { toast("Dolduruldu"); setTimeout(() => window.close(), 450); return; }
  } catch { /* içerik betiği yok */ }
  await copy(r);
  toast("Alan bulunamadı, kopyalandı");
}

async function openApp() {
  await native({ op: "open_app" });
  window.close();
}

document.addEventListener("keydown", (e) => {
  const vis = visibleRows();
  if (e.key === "ArrowDown" || e.key === "ArrowUp") {
    e.preventDefault();
    sel = (sel + (e.key === "ArrowDown" ? 1 : -1) + vis.length) % Math.max(1, vis.length);
    render();
    document.querySelector(".row.sel")?.scrollIntoView({ block: "nearest" });
  } else if (e.key === "Enter" && vis[sel]) {
    e.preventDefault();
    if (e.shiftKey && vis[sel].match && tabId !== null) fillPage(vis[sel]);
    else copy(vis[sel]);
  }
});
$("q").addEventListener("input", () => { sel = 0; render(); });
$("open").onclick = openApp;

(async () => {
  try {
    const [tab] = await chrome.tabs.query({ active: true, currentWindow: true });
    if (tab?.url) {
      const u = new URL(tab.url);
      if (u.protocol === "https:") { host = u.hostname; tabId = tab.id; }
    }
  } catch { /* sekme yok */ }
  if (host) {
    $("site").hidden = false;
    $("site").textContent = host;
  }
  $("q").focus();
  await load();
  requestAnimationFrame(tick);
})();
