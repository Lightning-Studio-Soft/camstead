// Camstead hub console (loopback only, no sign-in): cameras, live video with
// time-to-first-frame, snapshots, simulated detections and privacy mode,
// themed with the app's own themes. `?theme=<id>` previews a theme;
// `?bench=sub&n=8[&audio=1]` times n live starts and reports each to the hub
// log (hub/AGENTS.md → time-to-first-frame benchmark);
// `?soak=sub&seconds=60[&audio=1][&camera=<id>]` keeps one viewer open and
// reports each second (with `audio=1`, what it hears too).

const POLL_MS = 3000;
const SNAPSHOT_MS = 10000;
const FIRST_FRAME_MS = 15000;
const STORE = "camstead.hub.theme";

const KIND = {
  motion: "Motion",
  person: "Person",
  vehicle: "Vehicle",
  pet: "Pet",
  visitor: "Visitor",
  cry: "Crying",
};

const STATUS = {
  online: "Online",
  offline: "Offline",
  connecting: "Connecting",
  auth_failed: "Password changed",
  privacy: "Privacy on",
};

const svg = (body, fill = false) =>
  `<svg viewBox="0 0 24 24" aria-hidden="true" ${
    fill ? 'fill="currentColor"' : 'fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"'
  }>${body}</svg>`;

const ICON = {
  play: svg('<path d="M8 5.8v12.4a1 1 0 0 0 1.5.86l10.2-6.2a1 1 0 0 0 0-1.72L9.5 4.94A1 1 0 0 0 8 5.8z"/>', true),
  stop: svg('<rect x="6.5" y="6.5" width="11" height="11" rx="2.5"/>', true),
  camera: svg('<path d="M4.5 8.5h2.8l1.7-2.5h6l1.7 2.5h2.8a1 1 0 0 1 1 1V18a1 1 0 0 1-1 1h-15a1 1 0 0 1-1-1V9.5a1 1 0 0 1 1-1z"/><circle cx="12" cy="13.5" r="3.2"/>'),
  spark: svg('<path d="M12 3.5l1.9 5.1a2 2 0 0 0 1.2 1.2l5.1 1.9-5.1 1.9a2 2 0 0 0-1.2 1.2L12 20l-1.9-5.2a2 2 0 0 0-1.2-1.2L3.8 11.7l5.1-1.9a2 2 0 0 0 1.2-1.2z"/>'),
  eyeSlash: svg('<path d="M3.5 3.5l17 17"/><path d="M10.6 5.1A10 10 0 0 1 12 5c5.6 0 9 7 9 7a16 16 0 0 1-3 3.9M6.4 6.4A16 16 0 0 0 3 12s3.4 7 9 7a9 9 0 0 0 4.6-1.3"/><path d="M9.9 9.9a3 3 0 0 0 4.2 4.2"/>'),
  cameraSlash: svg('<path d="M3.5 3.5l17 17"/><path d="M8.5 6H13a2.5 2.5 0 0 1 2.5 2.5V13M15.5 10.5 21 7.5v9l-1.8-1"/><path d="M5 6.4A2.5 2.5 0 0 0 3 8.5v7A2.5 2.5 0 0 0 5.5 18H13a2.5 2.5 0 0 0 1.9-.9"/>'),
  lock: svg('<rect x="5" y="10.5" width="14" height="10" rx="2.5"/><path d="M8 10.5V8a4 4 0 0 1 8 0v2.5"/>'),
  video: svg('<rect x="2.5" y="6" width="13" height="12" rx="3"/><path d="M15.5 10.5 21 7.5v9l-5.5-3"/>'),
  home: svg('<path d="M4 10.5 12 4l8 6.5V19a1 1 0 0 1-1 1h-4.5v-5.5h-5V20H5a1 1 0 0 1-1-1z"/>'),
  shield: svg('<path d="M12 3.5 19 6v5.5c0 4.6-3 7.9-7 9-4-1.1-7-4.4-7-9V6z"/>'),
  check: svg('<path d="M5 12.5 10 17.5 19 7"/>'),
  alert: svg('<circle cx="12" cy="12" r="9"/><path d="M12 7.5v5.5M12 16.5v.01"/>'),
  move: svg('<path d="M12 3v18M3 12h18M12 3 9.5 5.5M12 3l2.5 2.5M12 21l-2.5-2.5M12 21l2.5-2.5M3 12l2.5-2.5M3 12l2.5 2.5M21 12l-2.5-2.5M21 12l-2.5 2.5"/>'),
  mic: svg('<rect x="9" y="3" width="6" height="11" rx="3"/><path d="M5.5 11a6.5 6.5 0 0 0 13 0M12 17.5V21"/>'),
  speaker: svg('<path d="M4 9.5h3.5L12 5.5v13l-4.5-4H4z"/><path d="M15.5 9a4 4 0 0 1 0 6M18 6.5a7.5 7.5 0 0 1 0 11"/>'),
  siren: svg('<path d="M6 18v-5a6 6 0 0 1 12 0v5M4 18h16v2.5H4zM12 3v1.5M4.5 6l1 1M19.5 6l-1 1"/>'),
};

const $ = (selector, root = document) => root.querySelector(selector);

async function api(path, options = {}) {
  const res = await fetch(path, options);
  if (!res.ok) {
    let message = `Hub answered ${res.status}`;
    try {
      const body = await res.json();
      if (body?.error?.message) message = body.error.message;
    } catch {}
    const error = new Error(message);
    error.status = res.status;
    throw error;
  }
  return res.status === 204 ? null : res.headers.get("content-type")?.includes("json") ? res.json() : res;
}

function toast(text, kind = "") {
  const el = document.createElement("div");
  el.className = `toast ${kind}`;
  el.innerHTML = kind === "error" ? ICON.alert : ICON.check;
  el.append(document.createTextNode(text));
  $("#toasts").append(el);
  setTimeout(() => {
    el.classList.add("out");
    setTimeout(() => el.remove(), 400);
  }, 2800);
}

// ---------------------------------------------------------------- themes

const themes = { index: null, byId: new Map(), choice: "system" };
const darkQuery = matchMedia("(prefers-color-scheme: dark)");

function savedChoice() {
  try {
    return JSON.parse(localStorage.getItem(STORE) || "null")?.choice || "system";
  } catch {
    return "system";
  }
}

function resolveTheme(choice) {
  const { index, byId } = themes;
  if (choice !== "system" && byId.has(choice)) return byId.get(choice);
  return byId.get(darkQuery.matches ? index.defaultDark : index.defaultLight);
}

function applyChoice(choice, { persist = true } = {}) {
  themes.choice = choice;
  const theme = resolveTheme(choice);
  window.camsteadTheme.apply(theme);
  const swatch = $("#theme-swatch").children;
  swatch[0].style.background = theme.colors.bg;
  swatch[1].style.background = theme.colors.primary;
  $("#theme-name").textContent = choice === "system" ? `Auto · ${theme.name}` : theme.name;
  for (const opt of document.querySelectorAll(".theme-opt")) {
    opt.setAttribute("aria-checked", String(opt.dataset.choice === choice));
  }
  if (persist) {
    try {
      const { index, byId } = themes;
      localStorage.setItem(
        STORE,
        JSON.stringify({ choice, theme, light: byId.get(index.defaultLight), dark: byId.get(index.defaultDark) }),
      );
    } catch {}
  }
}

function themeOption(choice, name, light, dark = light) {
  const opt = document.createElement("button");
  opt.type = "button";
  opt.className = "theme-opt";
  opt.role = "radio";
  opt.dataset.choice = choice;
  const preview = document.createElement("span");
  preview.className = "preview";
  preview.style.background =
    light === dark ? light.colors.bg : `linear-gradient(110deg, ${light.colors.bg} 50%, ${dark.colors.bg} 50%)`;
  for (const [color, width] of [
    [light.colors.primary, "38%"],
    [light.colors.surfaceRaised, "26%"],
    [dark.colors.primary, "18%"],
  ]) {
    const bar = document.createElement("i");
    bar.style.background = color;
    bar.style.width = width;
    preview.append(bar);
  }
  const label = document.createElement("span");
  label.className = "name";
  label.textContent = name;
  opt.append(preview, label);
  opt.addEventListener("click", () => {
    applyChoice(choice);
    $("#themes").close();
  });
  return opt;
}

async function loadThemes() {
  themes.index = await api("/dev/themes/index.json");
  const list = await Promise.all(themes.index.themes.map((t) => api(`/dev/themes/${t.id}.json`)));
  for (const theme of list) themes.byId.set(theme.id, theme);

  const { index, byId } = themes;
  const box = $("#theme-list");
  box.append(themeOption("system", "Match system", byId.get(index.defaultLight), byId.get(index.defaultDark)));
  for (const [brightness, title] of [
    ["light", "Light"],
    ["dark", "Dark"],
  ]) {
    const group = document.createElement("p");
    group.className = "group";
    group.textContent = title;
    box.append(group);
    for (const theme of list.filter((t) => t.brightness === brightness)) {
      box.append(themeOption(theme.id, theme.name, theme));
    }
  }

  const preview = new URLSearchParams(location.search).get("theme");
  applyChoice(preview && byId.has(preview) ? preview : savedChoice(), { persist: !preview });
  darkQuery.addEventListener("change", () => themes.choice === "system" && applyChoice("system"));
  requestAnimationFrame(() => requestAnimationFrame(() => document.documentElement.classList.add("ready")));
  const openThemes = () => {
    $("#themes").showModal();
    $('.theme-opt[aria-checked="true"]')?.focus({ focusVisible: false });
  };
  $("#theme-btn").addEventListener("click", openThemes);
  $("#themes-close").addEventListener("click", () => $("#themes").close());
  $("#themes").addEventListener("click", (e) => e.target === e.currentTarget && e.currentTarget.close());
  if (location.hash === "#themes") openThemes();
}

// ---------------------------------------------------------------- cameras

/** id → { el, cam, pc, session, quality, gen, snapAt, snapUrl, busy } */
const cards = new Map();

const activeKinds = (cam) =>
  Object.entries(cam.activity || {})
    .filter(([, on]) => on)
    .map(([kind]) => kind);

function createCard(cam, index) {
  const el = document.createElement("article");
  el.className = "cam";
  el.style.setProperty("--i", index);
  el.innerHTML = `
    <div class="media">
      <div class="shimmer"></div>
      <img alt="" decoding="async">
      <video muted autoplay playsinline></video>
      <div class="calm"></div>
      <div class="overlay top"><span class="live-pill"><i></i>Live</span><span class="quality"></span></div>
      <div class="overlay bottom badges"></div>
      <div class="spinner"></div>
    </div>
    <div class="body">
      <div class="title-row"><h3></h3><span class="status"><i></i><span></span></span></div>
      <p class="meta"></p>
      <div class="caps"></div>
      <div class="actions">
        <button class="btn primary" type="button" data-act="watch"></button>
        <div class="seg" role="group" aria-label="Quality">
          <button class="btn on" type="button" data-q="sub" aria-pressed="true">SD</button>
          <button class="btn" type="button" data-q="main" aria-pressed="false">HD</button>
        </div>
        <span class="spacer"></span>
        <button class="btn ghost icon" type="button" data-act="snapshot" title="Snapshot" aria-label="Open a snapshot">${ICON.camera}</button>
        <div class="menu">
          <button class="btn ghost icon" type="button" data-act="simulate" title="Simulate" aria-haspopup="menu" aria-label="Simulate a detection">${ICON.spark}</button>
          <div class="popover" role="menu"></div>
        </div>
      </div>
      <p class="stat"></p>
    </div>
    <label class="setting" hidden>
      <span class="setting-icon">${ICON.eyeSlash}</span>
      <span class="setting-text"><strong>Privacy mode</strong><span>Pauses video and alerts</span></span>
      <input type="checkbox" role="switch"><span class="track"></span>
    </label>`;
  const entry = { el, cam, pc: null, session: null, quality: "sub", gen: 0, snapAt: 0, snapUrl: null, busy: false };

  $('[data-act="watch"]', el).addEventListener("click", () => (entry.pc ? stop(entry) : watch(entry)));
  for (const b of el.querySelectorAll("[data-q]")) {
    b.addEventListener("click", () => {
      if (entry.quality === b.dataset.q) return;
      entry.quality = b.dataset.q;
      paintQuality(entry);
      if (entry.pc) watch(entry);
    });
  }
  $('[data-act="snapshot"]', el).addEventListener("click", () =>
    window.open(`/dev/cameras/${entry.cam.id}/snapshot?stream=main&t=${Date.now()}`, "_blank", "noopener"),
  );
  const menu = $(".menu", el);
  $('[data-act="simulate"]', el).addEventListener("click", (e) => {
    e.stopPropagation();
    const open = !menu.classList.contains("open");
    closeMenus();
    menu.classList.toggle("open", open);
  });
  $(".setting input", el).addEventListener("change", (e) => setPrivacy(entry, e.target.checked));
  $("video", el).addEventListener("dblclick", (e) => e.target.requestFullscreen?.());
  return entry;
}

function closeMenus() {
  for (const m of document.querySelectorAll(".menu.open")) m.classList.remove("open");
}
document.addEventListener("click", closeMenus);
document.addEventListener("keydown", (e) => e.key === "Escape" && closeMenus());

function paintQuality(entry) {
  for (const b of entry.el.querySelectorAll("[data-q]")) {
    const on = b.dataset.q === entry.quality;
    b.classList.toggle("on", on);
    b.setAttribute("aria-pressed", String(on));
  }
}

function setStat(entry, text, error = false) {
  const stat = $(".stat", entry.el);
  stat.textContent = text;
  stat.classList.toggle("error", error);
}

function calmFor(cam) {
  switch (cam.status) {
    case "privacy":
      return [ICON.eyeSlash, "Privacy on", "Camera is asleep"];
    case "offline":
      return [ICON.cameraSlash, "Offline", "Waiting for the camera"];
    case "auth_failed":
      return [ICON.lock, "Password changed", "Add the camera again"];
    default:
      return cam.capabilities.snapshot ? null : [ICON.video, "No pictures", "Live video only"];
  }
}

function update(entry, cam) {
  const { el } = entry;
  const was = entry.cam;
  entry.cam = cam;
  const caps = cam.capabilities;
  const online = cam.status === "online";

  $("h3", el).textContent = cam.name;
  const status = $(".status", el);
  status.className = `status ${cam.status}`;
  status.lastElementChild.textContent = STATUS[cam.status] || cam.status;
  $(".meta", el).textContent = [cam.model, cam.firmware, cam.host].filter(Boolean).join(" · ");

  const main = cam.streams.find((s) => s.id === "main");
  const chips = [
    main?.width ? [ICON.video, `${main.width}×${main.height} · ${main.fps} fps`] : null,
    caps.ptz ? [ICON.move, "Pan & tilt"] : null,
    caps.audio ? [ICON.speaker, "Sound"] : null,
    caps.talk ? [ICON.mic, "Talk"] : null,
    caps.siren ? [ICON.siren, "Siren"] : null,
  ].filter(Boolean);
  const capsKey = chips.map((c) => c[1]).join("|");
  if ($(".caps", el).dataset.key !== capsKey) {
    $(".caps", el).dataset.key = capsKey;
    $(".caps", el).innerHTML = chips.map(([icon, text]) => `<span class="cap">${icon}${text}</span>`).join("");
  }

  const kinds = online ? activeKinds(cam) : [];
  const badges = $(".badges", el);
  if (badges.dataset.key !== kinds.join("|")) {
    badges.dataset.key = kinds.join("|");
    badges.replaceChildren(
      ...kinds.map((kind) => {
        const b = document.createElement("span");
        b.className = `badge ${kind}`;
        b.textContent = KIND[kind] || kind;
        return b;
      }),
    );
  }

  const calm = calmFor(cam);
  el.classList.toggle("calm-on", Boolean(calm) && !entry.pc);
  if (calm) {
    const key = calm[1];
    if ($(".calm", el).dataset.key !== key) {
      $(".calm", el).dataset.key = key;
      $(".calm", el).innerHTML = `${calm[0]}<strong></strong><span></span>`;
      $(".calm strong", el).textContent = calm[1];
      $(".calm span", el).textContent = calm[2];
    }
  }
  el.classList.toggle("loading", online && caps.snapshot && !entry.snapUrl && !calm);
  if (!online && entry.snapUrl) {
    // A picture from before privacy mode (or an outage) is never shown again.
    URL.revokeObjectURL(entry.snapUrl);
    entry.snapUrl = null;
    $("img", el).classList.remove("ready");
    el.classList.remove("has-picture");
  }

  const watchBtn = $('[data-act="watch"]', el);
  watchBtn.innerHTML = entry.pc ? `${ICON.stop}Stop` : `${ICON.play}Watch`;
  watchBtn.disabled = !entry.pc && !online;
  $('[data-act="snapshot"]', el).disabled = !online || !caps.snapshot;
  const detections = caps.detections || [];
  $('[data-act="simulate"]', el).disabled = !online || detections.length === 0;
  const pop = $(".popover", el);
  if (pop.dataset.key !== detections.join("|")) {
    pop.dataset.key = detections.join("|");
    pop.replaceChildren(
      ...detections.map((kind) => {
        const item = document.createElement("button");
        item.type = "button";
        item.role = "menuitem";
        item.innerHTML = `<span class="dot ${kind}"></span>`;
        item.append(document.createTextNode(KIND[kind] || kind));
        item.addEventListener("click", () => simulate(entry, kind));
        return item;
      }),
    );
  }

  const sw = $(".setting", el);
  sw.hidden = !caps.privacy;
  const input = $("input", sw);
  input.checked = cam.status === "privacy";
  input.disabled = entry.busy || !(online || cam.status === "privacy");

  // A soak (`?soak=`) keeps its session through a reconnect: the hub's
  // part is what it measures.
  if (entry.pc && !online && !entry.soak) {
    stop(entry, { quiet: true });
    setStat(entry, cam.status === "privacy" ? "Privacy mode closed the video" : "The camera went away", cam.status !== "privacy");
  }
  if (was && was.status !== "online" && online) entry.snapAt = 0;
  if (online && caps.snapshot && !entry.pc && Date.now() - entry.snapAt > SNAPSHOT_MS) refreshSnapshot(entry);
}

async function refreshSnapshot(entry) {
  entry.snapAt = Date.now();
  const id = entry.cam.id;
  try {
    const res = await fetch(`/dev/cameras/${id}/snapshot?stream=sub&t=${entry.snapAt}`);
    if (!res.ok) throw new Error(String(res.status));
    const blob = await res.blob();
    if (entry.cam.status !== "online") return;
    const url = URL.createObjectURL(blob);
    const img = $("img", entry.el);
    img.onload = () => {
      img.classList.add("ready");
      entry.el.classList.add("has-picture");
      entry.el.classList.remove("loading");
    };
    img.src = url;
    if (entry.snapUrl) setTimeout((old) => URL.revokeObjectURL(old), 1000, entry.snapUrl);
    entry.snapUrl = url;
  } catch {
    entry.el.classList.remove("loading");
  }
}

function render(list) {
  const root = $("#cams");
  const seen = new Set();
  if (list.length === 0) {
    if (!$(".empty", root)) {
      root.innerHTML = `<div class="empty">${ICON.video}<strong>No cameras yet</strong><span>Add one from the Camstead app</span></div>`;
    }
  } else {
    $(".empty", root)?.remove();
    for (const sk of root.querySelectorAll(".skeleton")) sk.remove();
  }
  list.forEach((cam, i) => {
    seen.add(cam.id);
    let entry = cards.get(cam.id);
    if (!entry) {
      entry = createCard(cam, i);
      cards.set(cam.id, entry);
      root.append(entry.el);
    }
    update(entry, cam);
  });
  for (const [id, entry] of cards) {
    if (!seen.has(id)) {
      stop(entry, { quiet: true });
      entry.el.remove();
      cards.delete(id);
    }
  }
}

// ---------------------------------------------------------------- live video

window.__ttff = [];

async function watch(entry, { audio = false } = {}) {
  await stop(entry, { quiet: true });
  const { el, cam } = entry;
  const stream = entry.quality;
  const gen = ++entry.gen;
  const video = $("video", el);
  const t0 = performance.now();
  const pc = new RTCPeerConnection();
  entry.pc = pc;
  el.classList.add("connecting");
  el.classList.remove("calm-on");
  setStat(entry, "Connecting…");
  update(entry, entry.cam);

  const fail = (message, error) => {
    if (gen !== entry.gen) return;
    window.__ttff.push({ stream, error });
    stop(entry, { quiet: true });
    setStat(entry, message, true);
  };

  pc.addTransceiver("video", { direction: "recvonly" });
  if (audio) pc.addTransceiver("audio", { direction: "recvonly" }); // the phone app's offer shape
  pc.ontrack = (e) => {
    if (e.track.kind === "video") video.srcObject = new MediaStream([e.track]);
    if (e.track.kind === "audio") entry.onaudio?.(new MediaStream([e.track]));
  };
  pc.onconnectionstatechange = () => {
    if (pc.connectionState === "failed") fail("The video connection failed", "connection failed");
  };
  await pc.setLocalDescription(await pc.createOffer());
  await new Promise((resolve) => {
    if (pc.iceGatheringState === "complete") return resolve();
    pc.onicegatheringstatechange = () => pc.iceGatheringState === "complete" && resolve();
    setTimeout(resolve, 1500);
  });
  const offerMs = Math.round(performance.now() - t0);
  setTimeout(() => {
    if (gen === entry.gen && !el.classList.contains("playing")) fail("No video from the camera yet", "timeout");
  }, FIRST_FRAME_MS);

  let res;
  try {
    res = await fetch(`/dev/live/${cam.id}/${stream}`, { method: "POST", body: pc.localDescription.sdp });
  } catch {
    return fail("The hub isn't answering", "hub unreachable");
  }
  if (gen !== entry.gen) return;
  if (!res.ok) {
    let message = `Hub answered ${res.status}`;
    try {
      message = (await res.json()).error.message;
    } catch {}
    return fail(message, `hub ${res.status}`);
  }
  entry.session = res.headers.get("x-camstead-session");
  try {
    await pc.setRemoteDescription({ type: "answer", sdp: await res.text() });
  } catch (e) {
    return fail("The hub's answer was rejected", `answer rejected: ${e}`);
  }
  window.__answered = (window.__answered || 0) + 1;
  const answerMs = Math.round(performance.now() - t0);

  video.requestVideoFrameCallback((_now, meta) => {
    if (gen !== entry.gen) return;
    const firstFrameMs = Math.round(performance.now() - t0);
    window.__ttff.push({ stream, offerMs, answerMs, firstFrameMs, size: `${meta.width}x${meta.height}` });
    el.classList.remove("connecting");
    el.classList.add("playing");
    $(".quality", el).textContent = `${stream === "main" ? "HD" : "SD"} · ${meta.width}×${meta.height}`;
    setStat(entry, `First frame ${firstFrameMs} ms · offer ${offerMs} ms · answer ${answerMs} ms`);
  });
}

async function stop(entry, { quiet = false } = {}) {
  entry.gen++;
  const pc = entry.pc;
  const session = entry.session;
  entry.pc = null;
  entry.session = null;
  pc?.close();
  if (session) fetch(`/dev/live/${session}`, { method: "DELETE" }).catch(() => {});
  const video = $("video", entry.el);
  video.srcObject = null;
  entry.el.classList.remove("playing", "connecting");
  if (!quiet) setStat(entry, "");
  update(entry, entry.cam);
}

// ---------------------------------------------------------------- actions

async function simulate(entry, kind) {
  closeMenus();
  try {
    await api(`/dev/cameras/${entry.cam.id}/simulate/${kind}`, { method: "POST" });
    toast(`${KIND[kind] || kind} for 6 s on ${entry.cam.name}`);
    poll();
  } catch (e) {
    toast(e.message, "error");
  }
}

async function setPrivacy(entry, on) {
  entry.busy = true;
  update(entry, entry.cam);
  try {
    const cam = await api(`/dev/cameras/${entry.cam.id}/privacy`, {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ on }),
    });
    entry.busy = false;
    update(entry, cam);
    toast(on ? `${cam.name} is asleep` : `${cam.name} is awake`);
  } catch (e) {
    entry.busy = false;
    update(entry, entry.cam);
    toast(e.message, "error");
  }
}

// ---------------------------------------------------------------- hub

let failures = 0;

async function poll() {
  try {
    const [hub, { cameras }] = await Promise.all([api("/dev/hub"), api("/dev/cameras")]);
    if (failures > 0) toast("Hub is back");
    failures = 0;
    $("#hub-name").textContent = hub.name;
    document.title = `${hub.name} · Camstead hub`;
    const online = cameras.filter((c) => c.status === "online").length;
    $("#hub-meta").textContent = `${cameras.length} ${cameras.length === 1 ? "camera" : "cameras"} · ${online} online`;
    const mode = $("#mode");
    mode.hidden = false;
    mode.innerHTML = hub.mode === "away" ? `${ICON.shield}Away` : `${ICON.home}Home`;
    const time = new Date(hub.time).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });
    $("#foot").textContent = `Loopback console · no sign-in · hub ${hub.version} · ${time}`;
    render(cameras);
    $("#cams-hint").textContent = `Updated ${new Date().toLocaleTimeString([], { hour: "2-digit", minute: "2-digit", second: "2-digit" })}`;
  } catch {
    failures++;
    $("#hub-meta").textContent = "Hub not answering · retrying";
    if (failures === 1) toast("Hub not answering", "error");
  }
}

// ---------------------------------------------------------------- benchmark

function report(o) {
  return fetch("/dev/report", { method: "POST", body: JSON.stringify(o) });
}

async function bench() {
  const q = new URLSearchParams(location.search);
  const stream = q.get("bench");
  if (!stream) return;
  const n = +(q.get("n") || 5);
  const audio = q.get("audio") === "1";
  const entry = cards.values().next().value;
  if (!entry) return report({ error: "no camera" });
  entry.quality = stream === "main" ? "main" : "sub";
  paintQuality(entry);
  for (let i = 0; i < n; i++) {
    const before = window.__ttff.length;
    watch(entry, { audio });
    const t = performance.now();
    while (window.__ttff.length === before && performance.now() - t < 15000) {
      await new Promise((r) => setTimeout(r, 20));
    }
    report(window.__ttff[window.__ttff.length - 1] || { stream, error: "timeout", trial: i, answered: window.__answered || 0 });
    await new Promise((r) => setTimeout(r, 800 + Math.random() * 2200));
  }
  report({ done: true });
}

// ---- media and storage (2026-10-17): one viewer for a while.
// `?soak=sub&seconds=120` keeps one live session open and reports, every
// second, the frames decoded so far and the picture's size: a camera's
// new resolution shows as a new size while the frames go on.
async function soak() {
  const q = new URLSearchParams(location.search);
  const stream = q.get("soak");
  if (!stream) return;
  const seconds = +(q.get("seconds") || 60);
  const audio = q.get("audio") === "1";
  const camera = q.get("camera");
  const entry = camera ? cards.get(camera) : cards.values().next().value;
  if (!entry) return report({ error: "no camera" });
  entry.quality = stream === "main" ? "main" : "sub";
  entry.soak = true;
  paintQuality(entry);
  const started = performance.now();
  let heard = null;
  entry.onaudio = (s) => (heard = listen(s));
  watch(entry, { audio });
  const video = $("video", entry.el);
  for (let s = 1; s <= seconds; s++) {
    await new Promise((r) => setTimeout(r, 1000));
    const quality = video.getVideoPlaybackQuality ? video.getVideoPlaybackQuality() : {};
    report({
      soak: stream,
      camera: entry.cam.id,
      second: s,
      sinceStartMs: Math.round(performance.now() - started),
      frames: quality.totalVideoFrames ?? null,
      dropped: quality.droppedVideoFrames ?? null,
      size: `${video.videoWidth}x${video.videoHeight}`,
      state: entry.pc ? entry.pc.connectionState : "closed",
      ...(audio ? { audio: await audioStats(entry.pc, heard) } : {}),
    });
  }
  report({ soak: stream, camera: entry.cam.id, done: true });
}

// ---- G.711 (ADR 0050): what a soak hears. An analyser on the received
// track counts the 20 ms ticks where the test pattern's 1 kHz beep or its
// 440 Hz bed is the loudest (Chrome feeds a remote track to Web Audio only
// while a media element plays it: a muted one).
function listen(stream) {
  const el = new Audio();
  el.muted = true;
  el.srcObject = stream;
  el.play().catch(() => {});
  const ctx = new AudioContext();
  ctx.resume().catch(() => {});
  const an = ctx.createAnalyser();
  an.fftSize = 2048;
  an.smoothingTimeConstant = 0;
  ctx.createMediaStreamSource(stream).connect(an);
  const bins = new Float32Array(an.frequencyBinCount);
  const at = (hz) => {
    const i = Math.round((hz / ctx.sampleRate) * an.fftSize);
    return Math.max(bins[i - 1], bins[i], bins[i + 1]);
  };
  const heard = { beep: 0, bed: 0, quiet: 0, rate: ctx.sampleRate };
  setInterval(() => {
    an.getFloatFrequencyData(bins);
    const beep = at(1000);
    const bed = at(440);
    if (beep > -45 && beep > bed + 10) heard.beep++;
    else if (bed > -70 && bed > beep + 10) heard.bed++;
    else heard.quiet++;
  }, 20);
  return heard;
}

// The audio receiver's numbers so far (getStats' inbound-rtp; its levels stay
// 0 behind the muted element, so the analyser's ticks are what was heard).
async function audioStats(pc, heard) {
  let rtp = null;
  try {
    (await pc?.getStats())?.forEach((r) => {
      if (r.type === "inbound-rtp" && r.kind === "audio") rtp = r;
    });
  } catch {}
  return {
    codec: rtp ? rtp.codecId : null,
    packets: rtp?.packetsReceived ?? 0,
    samples: rtp?.totalSamplesReceived ?? 0,
    concealed: rtp?.concealedSamples ?? 0,
    beep: heard?.beep ?? 0,
    bed: heard?.bed ?? 0,
    quiet: heard?.quiet ?? 0,
  };
}

// ---------------------------------------------------------------- start

loadThemes().catch(() => {
  document.documentElement.classList.add("ready");
  toast("Themes unavailable", "error");
});
await poll();
setInterval(poll, POLL_MS);
bench();
soak();
