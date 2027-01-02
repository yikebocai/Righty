(() => {
  "use strict";

  const ui = rightyLocale.label;
  rightyLocale.init();
  const android = navigator.userAgent.includes(" RightyAndroid/");
  const state = {
    csrfToken: "",
    device: null,
    threads: [],
    files: [],
    projects: [],
    hasAllowlist: true,
    codexConnected: false,
    currentThreadId: null,
    snapshot: null,
    bots: [],
    botSpans: [],
    composerText: "",
    mentionTarget: null,
    draftClientMsgId: null,
    pending: new Map(),
    unconfirmed: new Set(),
    outbox: new Map(),
    get submitting() { return this.pending.has(this.currentThreadId); },
    eventSource: null,
    sseState: "idle",
  };

  const $ = (id) => document.getElementById(id);

  function genId() {
    if (window.crypto && typeof window.crypto.randomUUID === "function") {
      return window.crypto.randomUUID();
    }
    return "msg-" + Date.now() + "-" + Math.random().toString(16).slice(2);
  }

  function escapeHtml(raw) {
    return String(raw ?? "")
      .replace(/&/g, "&amp;")
      .replace(/</g, "&lt;")
      .replace(/>/g, "&gt;")
      .replace(/"/g, "&quot;")
      .replace(/'/g, "&#39;");
  }

  function safeLink(value) {
    if (!/^https?:\/\//i.test(value) || /[\x00-\x20\\]/.test(value)) return "";
    try {
      const url = new URL(value);
      return url.hostname && !url.username && !url.password ? url.href : "";
    } catch (_) { return ""; }
  }

  function mediaPath(item, index, kind = "content") {
    const params = new URLSearchParams({ turn: item.turnId, item: item.id, index, kind });
    return "/api/threads/" + encodeURIComponent(state.currentThreadId) + "/image?" + params;
  }

  function thumbnail(src, label) {
    return `<button class="photo" type="button" aria-label="${ui("查看图片")}"><img loading="lazy" decoding="async" ` +
      'referrerpolicy="no-referrer" src="' + escapeHtml(src) + '" alt="' + escapeHtml(label || ui("图片")) + '"></button>';
  }

  const markdown = window.markdownit({ html: false, linkify: true, breaks: true });
  markdown.linkify.set({ fuzzyEmail: false, fuzzyLink: false });
  const validateLink = markdown.validateLink;
  markdown.validateLink = href => href.startsWith("file:///") || validateLink(href);
  function fileAttrs(item, file) {
    return 'data-file="' + escapeHtml(file.ref) + '" data-item="' + escapeHtml(item.id) +
      '" data-turn="' + escapeHtml(item.turnId) + '" data-name="' + escapeHtml(file.name) +
      '" data-line="' + (Number(file.line) || 0) + '"';
  }
  function fileCard(item, file) {
    return '<button type="button" class="file-card" ' + fileAttrs(item, file) + '>' +
      icon("M5 3h9l5 5v13H5zM14 3v6h5M9 13h6m-6 4h4", 22) +
      '<span>' + escapeHtml(file.name) + '</span>' + icon("m9 6 6 6-6 6", 16) + '</button>';
  }
  const rules = markdown.renderer.rules;
  rules.link_open = (tokens, index, _options, env) => {
    const href = tokens[index].attrGet("href") || "";
    const bot = env.item?.type === "userMessage" && href.match(/^plugin:\/\/([^@/\s)]+)@righty\/?$/);
    if (bot && tokens[index + 1]?.content?.startsWith("@")) {
      env.item.inlineBots.add(bot[1]);
      env.links.push("span");
      return '<span class="bot-token">';
    }
    const url = safeLink(href);
    if (url && !env.item?.preview && /^http:\/\/(?:localhost|127\.0\.0\.1|0\.0\.0\.0|\[::1\]):\d+\//i.test(url)) {
      env.links.push("button");
      return '<button type="button" class="file-link chat-link" data-site="' + escapeHtml(url) + '">';
    }
    const file = !url && env.item?.files?.find(f => f.href && markdown.normalizeLink(f.href) === href);
    if (file) {
      env.links.push("button");
      return '<button type="button" class="file-link chat-link" ' + fileAttrs(env.item, file) + '>';
    }
    env.links.push(url ? "a" : "span");
    if (!url) return "<span>";
    return '<a class="chat-link" href="' + escapeHtml(url) + '" rel="noopener noreferrer"' +
      (android ? "" : ' target="_blank"') + ">";
  };
  rules.link_close = (_tokens, _index, _options, env) => "</" + env.links.pop() + ">";
  rules.image = (tokens, index, _options, env) => {
    const token = tokens[index];
    const src = token.attrGet("src") || "";
    const link = safeLink(src);
    // A document preview must not contact external image hosts.
    if (env.item?.preview) return escapeHtml(token.content || ui("图片"));
    if (link.startsWith("https://")) return thumbnail(link, token.content);
    const position = env.item?.markdownImages?.findIndex(path => markdown.normalizeLink(path) === src) ?? -1;
    if (position >= 0) return thumbnail(mediaPath(env.item, position, "markdown"), token.content);
    return escapeHtml(token.content || ui("图片"));
  };
  rules.fence = rules.code_block = (tokens, index) => {
    const block = tokens[index];
    const language = block.info.trim().split(/\s+/)[0] || ui("代码");
    return '<div class="code-block"><div class="code-head">' + escapeHtml(language) +
      `<button type="button" class="copy" aria-label="${ui("复制代码")}">` + copyIcon() +
      '</button></div><pre><code>' + escapeHtml(block.content) + '</code></pre></div>';
  };
  rules.table_open = () => `<div class="table-scroll" tabindex="0" role="region" aria-label="${ui("数据表格")}"><table>`;
  rules.table_close = () => "</table></div>";
  // The app CSP disallows inline styles, including markdown-it's alignment styles.
  rules.th_open = rules.td_open = (tokens, i) => {
    const token = tokens[i];
    const align = token.attrGet("style")?.match(/^text-align:(left|center|right)$/)?.[1];
    return "<" + token.tag + (align ? ' class="align-' + align + '"' : "") + ">";
  };
  markdown.core.ruler.after("inline", "task-lists", (state) => {
    for (let i = 2; i < state.tokens.length; i++) {
      const entry = state.tokens[i];
      if (entry.type !== "inline" || state.tokens[i - 2].type !== "list_item_open") continue;
      const first = entry.children?.[0];
      const mark = first?.type === "text" && first.content.match(/^\[([xX ])\]\s+/);
      if (!mark) continue;
      state.tokens[i - 2].attrSet("class", mark[1] === " " ? "todo" : "todo done");
      first.content = first.content.slice(mark[0].length);
    }
  });

  function renderMarkdown(raw, item) {
    const text = String(raw || "");
    try { return markdown.render(text, { item, links: [] }); }
    catch (_) { return "<p>" + escapeHtml(text) + "</p>"; }
  }

  function formatTime(isoOrEpoch) {
    if (!isoOrEpoch) return "";
    let d;
    if (typeof isoOrEpoch === "number") {
      d = new Date(isoOrEpoch > 1e12 ? isoOrEpoch : isoOrEpoch * 1000);
    } else {
      d = new Date(isoOrEpoch);
    }
    if (Number.isNaN(d.getTime())) return "";
    const clock = d.toLocaleTimeString(document.documentElement.lang, { hour12: false, hour: "2-digit", minute: "2-digit" });
    return d.toDateString() === new Date().toDateString()
      ? clock : d.toLocaleDateString(document.documentElement.lang, { month: "short", day: "numeric" }) + " " + clock;
  }

  let toastTimer = null;
  function showToast(msg, duration = 2600) {
    const el = $("toast");
    el.textContent = msg;
    el.classList.remove("hidden");
    clearTimeout(toastTimer);
    toastTimer = setTimeout(() => el.classList.add("hidden"), duration);
  }

  let activityPoll;
  function showView(name) {
    clearTimeout(activityPoll);
    for (const id of ["view-loading", "view-pair", "view-threads", "view-thread"]) {
      $(id).classList.toggle("active", id === `view-${name}`);
    }
  }

  async function api(path, options = {}) {
    if (options.signal) return requestJson(path, options);
    const controller = new AbortController();
    const timer = setTimeout(() => controller.abort(), 30000);
    try {
      return await requestJson(path, { ...options, signal: controller.signal });
    } catch (error) {
      if (controller.signal.aborted || !error.status) {
        throw new Error(ui("未收到 Mac 确认，请先刷新查看结果，避免重复操作"));
      }
      throw error;
    } finally {
      clearTimeout(timer);
    }
  }

  async function requestJson(path, options) {
    const device = state.device;
    const headers = Object.assign({}, options.headers || {});
    const method = (options.method || "GET").toUpperCase();
    if (options.json !== undefined) {
      headers["Content-Type"] = "application/json";
    }
    if (method !== "GET" && method !== "HEAD" && state.csrfToken) {
      headers["X-CSRF-Token"] = state.csrfToken;
    }
    const resp = await fetch(path, {
      method,
      headers,
      signal: options.signal,
      credentials: "same-origin",
      redirect: "error",
      body: options.json !== undefined ? JSON.stringify(options.json) : options.body,
    });
    let data = null;
    try {
      if (options.file && resp.ok && resp.headers.get("Content-Type")?.startsWith("image/")) {
        data = {kind:"image", blob:await resp.blob(), size:Number(resp.headers.get("X-File-Size")),
          pages:Number(resp.headers.get("X-Page-Count"))};
      } else data = await resp.json();
    } catch (_) {
      data = null;
    }
    if (device !== state.device) throw new Error(ui("设备配对已改变"));
    if (resp.ok && !data) throw new Error(ui("Mac 响应不完整"));
    if (!resp.ok && data?.message) data.message = ui(data.message);
    if (resp.status === 401 && path !== "/api/pair/exchange" && path !== "/api/auth/me") {
      handleAuthLost(data?.message || ui("设备会话已失效或被撤销，请重新配对。"));
      const err = new Error(data?.message || "unauthorized");
      err.status = 401;
      err.data = data;
      throw err;
    }
    if (!resp.ok) {
      const err = new Error(data?.message || `${ui("请求失败")} (${resp.status})`);
      err.status = resp.status;
      err.data = data;
      throw err;
    }
    return data;
  }

  async function readWithTimeout(path, controller = new AbortController()) {
    const timer = setTimeout(() => controller.abort(), 10000);
    try {
      return await api(path, { signal: controller.signal });
    } finally {
      clearTimeout(timer);
    }
  }

  let activityTimer;
  let historyRequest;
  function closeStream() {
    if (state.renderFrame) cancelAnimationFrame(state.renderFrame);
    state.renderFrame = null;
    selectionDeferred = false;
    historyRequest?.abort();
    historyRequest = null;
    $("history-status").textContent = "";
    clearInterval(activityTimer);
    $("activity").classList.add("hidden");
    clearTimeout(state.firstFrame);
    clearTimeout(state.retry);
    clearTimeout(state.queueRefresh);
    if (state.eventSource) {
      state.eventSource.close();
      state.eventSource = null;
    }
    state.sseState = "idle";
  }

  function handleAuthLost(message) {
    webPreview.close();
    closeFile();
    closeStream();
    state.csrfToken = "";
    state.device = null;
    for (const messages of state.outbox.values()) {
      for (const message of messages) releaseFiles(message.files);
    }
    state.outbox.clear();
    $("outbox").replaceChildren();
    state.pending.clear();
    state.unconfirmed.clear();
    firstMessage();
    state.currentThreadId = null;
    state.snapshot = null;
    releaseFiles(state.files);
    for (const draft of drafts.values()) releaseFiles(draft.files);
    state.files = [];
    renderFiles();
    closeImage();
    drafts.clear();
    pendingModels.clear();
    state.threads = [];
    state.nextCursor = null;
    state.listRequest = null;
    state.projects = [];
    state.codexConnected = false;
    collapsed.clear();
    sharedCollapsed.clear();
    expanded.clear();
    $("shared-filter").setAttribute("aria-pressed", "false");
    state.bots = [];
    $("thread-filter").value = "";
    $("composer-input").value = "";
    paintComposerBots([]);
    state.botSpans = [];
    state.composerText = "";
    state.mentionTarget = null;
    $("timeline-items").replaceChildren();
    $("approvals-dock").replaceChildren();
    $("queue-items-list").replaceChildren();
    renderThreadsList();
    closeSheets();
    $("pair-error").textContent = message;
    if (android) $("view-pair").classList.add("manual");
    $("pair-error").classList.remove("hidden");
    showView("pair");
  }

  // Sheets & Modals
  function closeSheets() {
    state.mentionTarget = null;
    $("sheet-backdrop").classList.add("hidden");
    $("sheet-bots").classList.add("hidden");
    $("sheet-menu").classList.add("hidden");
    if ($("menu-actions-list").querySelector(".ask-submit")) $("menu-actions-list").replaceChildren();
  }

  function openSheet(id) {
    const target = id === "sheet-bots" ? state.mentionTarget : null;
    $("toast").classList.add("hidden");
    $("composer-input").blur();
    closeSheets();
    state.mentionTarget = target;
    $("sheet-backdrop").classList.remove("hidden");
    $(id).classList.remove("hidden");
  }

  // Pairing
  function consumeHashPairCode() {
    const hash = window.location.hash || "";
    const match = hash.match(/pair=([A-Za-z0-9-]+)/i);
    if (match) {
      $("pair-code-input").value = match[1].toUpperCase();
      window.history.replaceState(null, "", window.location.pathname + window.location.search);
    }
  }

  async function submitPair(event) {
    event.preventDefault();
    const code = $("pair-code-input").value.trim();
    const deviceName = $("pair-device-input").value.trim() || (android ? "Righty · Android" : ui("手机浏览器"));
    $("pair-error").classList.add("hidden");
    $("pair-submit-btn").disabled = true;
    try {
      const res = await api("/api/pair/exchange", {
        method: "POST",
        json: { code, deviceName },
      });
      state.csrfToken = res.csrfToken || "";
      state.device = res.device;
      $("pair-code-input").value = "";
      showToast(ui("配对成功"));
      await enterThreadsView();
    } catch (err) {
      $("pair-error").textContent = err.message || ui("配对失败，请重试。");
      $("pair-error").classList.remove("hidden");
    } finally {
      $("pair-submit-btn").disabled = false;
    }
  }

  // Thread List
  async function enterThreadsView() {
    webPreview.close();
    closeFile();
    saveDraft();
    state.files = [];
    renderFiles();
    closeImage();
    closeStream();
    closeSheets();
    state.currentThreadId = null;
    state.snapshot = null;
    state.botSpans = [];
    state.composerText = "";
    state.mentionTarget = null;
    showView("threads");
    await refreshThreads();
  }

  function updateGlobalConnIndicator(connected) {
    state.codexConnected = !!connected;
    $("btn-new-thread").disabled = !connected;
    const dot = $("global-conn-dot");
    dot.classList.toggle("online", !!connected);
    dot.classList.toggle("offline", !connected);
    $("global-conn-text").textContent = connected ? ui("已连接 Mac") : ui("Mac 共享服务未连接");
  }

  function updatedTime(thread) {
    const time = thread.updatedAt || thread.createdAt || 0;
    if (!Number.isFinite(Number(time))) return Date.parse(time) || 0;
    return Number(time) * (Number(time) > 1e12 ? 1 : 1000);
  }

  function scheduleActivityPoll(request) {
    const visible = () => request === state.listRequest && !document.hidden &&
      $("view-threads").classList.contains("active");
    if (!visible()) return;
    clearTimeout(activityPoll);
    activityPoll = setTimeout(async () => {
      if (!visible()) return;
      try {
        const {activity, liveThreadIds} = await readWithTimeout("/api/activity");
        if (!visible() || !activity) return;
        // Older bridges report activity only. Preserve their last known mode.
        const live = Array.isArray(liveThreadIds) ? new Set(liveThreadIds) : null;
        const unknown = new Set([...Object.keys(activity), ...(live || [])]);
        let changed = false;
        for (const t of state.threads) {
          unknown.delete(t.id);
          const next = activity[t.id] || null;
          const mode = live ? (live.has(t.id) ? "live" : "history") : t.mode;
          if (next !== t.activity || mode !== t.mode) {
            t.mode = mode;
            t.activity = next;
            changed = true;
          }
        }
        if (changed) renderThreadsList();
        // Include a conversation started on the Mac while this view stayed open.
        if (!request.paged && [...unknown].some(id => !request.discovered.has(id))) {
          refreshThreads(false, unknown);
          return;
        }
      } catch (error) {
        if (error.status === 404 || error.status === 401) return;
      }
      scheduleActivityPoll(request);
    }, 5000);
  }

  async function refreshThreads(more = false, discovered = new Set()) {
    clearTimeout(activityPoll);
    const request = { paged: more === true, discovered };
    state.listRequest = request;
    const cursor = more === true && state.nextCursor;
    $("older-threads").disabled = true;
    $("retry-list").classList.add("hidden");
    try {
      const data = await readWithTimeout("/api/threads?view=projects" +
        (cursor ? "&cursor=" + encodeURIComponent(cursor) : ""));
      if (state.listRequest !== request) return;
      const threads = cursor ? [...data.threads, ...state.threads] : data.threads || [];
      // An old page can repeat explicit thread grants. Keep the newest copy.
      threads.sort((a, b) => updatedTime(b) - updatedTime(a));
      const byId = new Map();
      const rank = new Map();
      for (const thread of threads) {
        if (byId.has(thread.id)) continue;
        byId.set(thread.id, thread);
        const group = thread.project?.id;
        if (group && !rank.has(group)) rank.set(group, rank.size);
      }
      state.threads = [...byId.values()];
      state.nextCursor = data.nextCursor;
      state.projects = (data.projects || []).sort((a, b) =>
        (rank.get(a.group) ?? rank.size) - (rank.get(b.group) ?? rank.size));
      state.hasAllowlist = data.hasAllowlist !== false;
      updateGlobalConnIndicator(data.codexConnected);
      renderThreadsList();
      if (data.activitySupported || state.threads.some(t => "activity" in t)) scheduleActivityPoll(request);
    } catch (err) {
      if (state.listRequest === request && err.status !== 401) {
        updateGlobalConnIndicator(false);
        if (!cursor) $("retry-list").classList.remove("hidden");
        showToast(err.message || ui("刷新失败"));
      }
    } finally {
      if (state.listRequest === request) $("older-threads").disabled = false;
    }
  }

  const collapsed = new Set();
  const sharedCollapsed = new Set();
  const expanded = new Set();
  const folderIcon = () => icon("M3 7V5a1 1 0 0 1 1-1h5l2 3h9a1 1 0 0 1 1 1v10a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V7Zm0 2h18", 19);
  const newIcon = () => icon("M12 5v14M5 12h14", 20);

  function taskState(thread) {
    if ("activity" in thread) return thread.activity;
    if (thread.pendingApprovals) return "approval";
    return thread.statusType === "active" ? "running" : null;
  }

  function taskBadge(thread) {
    switch (taskState(thread)) {
      case "running": return '<span class="pill pill-live task-running">' + ui("进行中") + '</span>';
      case "approval": return '<span class="pill pill-danger">' + ui("待审批") + '</span>';
      case "input": return '<span class="pill pill-history">' + ui("待回复") + '</span>';
      case "waiting": return '<span class="pill pill-history">' + ui("等待更新") + '</span>';
      default: return thread.mode === "live" ? '<span class="pill task-idle">' + ui("共享") + '</span>' : "";
    }
  }

  function renderThreadsList() {
    const list = $("project-groups");
    list.replaceChildren();
    $("older-threads").classList.toggle("hidden", !state.nextCursor);
    const shared = $("shared-filter").getAttribute("aria-pressed") === "true";
    $("shared-count").textContent = String(state.threads.filter(t => t.mode === "live").length);
    const query = $("thread-filter").value.trim().toLowerCase();
    $("threads-empty-allowlist").classList.toggle("hidden", state.hasAllowlist);
    $("threads-empty").classList.toggle("hidden", !state.hasAllowlist || !!state.threads.length);
    $("btn-new-thread").disabled = !state.codexConnected;
    const foldedGroups = shared ? sharedCollapsed : collapsed;
    const groups = new Map();
    for (const t of state.threads) {
      if (shared && t.mode !== "live") continue;
      const project = t.project || { id: t.cwd || "-", name: t.cwd?.split("/").pop() || ui("未归类"), order: 0 };
      if (query && ![t.title, t.preview, t.cwd, project.name].some(x => x?.toLowerCase().includes(query))) continue;
      if (!groups.has(project.id)) groups.set(project.id, { ...project, threads: [] });
      groups.get(project.id).threads.push(t);
    }
    $("no-results").textContent = query ? ui("没有匹配的会话") : ui("暂无共享会话，点右上角新建即可开始。");
    $("no-results").classList.toggle("hidden", !(query || shared) || groups.size > 0 || !state.threads.length);
    // Insertion order follows the most recently updated matching conversation.
    for (const group of groups.values()) {
      const targets = state.projects.filter(p => p.group === group.id);
      const hint = targets[0]?.hint;
      const running = group.threads.filter(t => taskState(t) === "running").length;
      const section = document.createElement("section");
      section.className = "thread-group";
      section.innerHTML = `<div class="group-header">
        <button type="button" class="project-toggle">${folderIcon()}
          <span class="project-title">${escapeHtml(group.name)}${hint ? "<small>" + escapeHtml(hint) + "</small>" : ""}</span>
          ${running ? '<span class="pill pill-live task-running">' + running + ui(" 个运行中") + '</span>' : ""}
          <span class="group-count">${group.threads.length}</span>${icon("m6 9 6 6 6-6", 15)}
        </button>
        ${targets.length ? '<button type="button" class="project-new" aria-label="' + escapeHtml(ui("在 ") + group.name + ui(" 新建会话")) + '">' + newIcon() + '</button>' : ""}
      </div><div class="thread-list"></div>`;
      const toggle = section.querySelector(".project-toggle");
      const body = section.querySelector(".thread-list");
      const add = section.querySelector(".project-new");
      if (add) add.onclick = () => targets.length === 1 ? beginDraft(targets[0]) : chooseProject(targets);
      function renderGroup() {
        const folded = !query && foldedGroups.has(group.id);
        toggle.setAttribute("aria-expanded", String(!folded));
        body.classList.toggle("hidden", folded);
        if (folded) return;
        const all = query || expanded.has(group.id);
        const visible = all ? group.threads : group.threads.filter((t, index) =>
          index < 4 || taskState(t) || t.mode === "live");
        body.innerHTML = visible.map(t => {
          return `<button class="thread-card" type="button" data-thread-id="${escapeHtml(t.id)}">
            <span class="thread-card-title">${escapeHtml(t.title || t.preview || ui("新会话"))}</span>
            ${taskBadge(t)}
            <time>${escapeHtml(formatTime(t.updatedAt || t.createdAt))}</time>
          </button>`;
        }).join("");
        if (!query && group.threads.length > 4 && (all || visible.length < group.threads.length)) {
          const more = document.createElement("button");
          more.className = "project-more";
          more.type = "button";
          more.textContent = all ? ui("收起") : ui("再显示 ") + (group.threads.length - visible.length) + ui(" 条");
          more.onclick = () => {
            if (all) expanded.delete(group.id);
            else expanded.add(group.id);
            renderGroup();
            if (all) section.scrollIntoView({ block: "nearest" });
          };
          body.append(more);
        }
      }
      toggle.onclick = () => {
        if (query) $("thread-filter").value = "";
        if (toggle.getAttribute("aria-expanded") === "true") foldedGroups.add(group.id);
        else foldedGroups.delete(group.id);
        if (query) renderThreadsList();
        else renderGroup();
      };
      renderGroup();
      list.append(section);
    }
  }

  function chooseProject(targets) {
    $("sheet-menu-title").textContent = ui("选择项目");
    const area = $("menu-actions-list");
    area.innerHTML = `<input id="project-filter" type="search" placeholder="${ui("搜索项目")}" aria-label="${ui("搜索项目")}">`;
    if (!targets.length) {
      area.innerHTML = `<p class="muted">${ui("请在 Mac 上更新桥接，并授权至少一个项目目录。")}</p>`;
    } else {
      const field = $("project-filter");
      const results = document.createElement("div");
      area.append(results);
      function filter() {
        const q = field.value.trim().toLowerCase();
        results.replaceChildren();
        for (const target of targets) {
          if (q && !(target.name + " " + target.hint).toLowerCase().includes(q)) continue;
          const item = document.createElement("button");
          item.type = "button";
          item.className = "project-choice";
          item.innerHTML = folderIcon() + "<span>" + escapeHtml(target.name) +
            (target.hint ? "<small>" + escapeHtml(target.hint) + "</small>" : "") + "</span>" + icon("m9 6 6 6-6 6", 16);
          item.onclick = () => beginDraft(target);
          results.append(item);
        }
        if (!results.childElementCount) results.innerHTML = `<p class="muted">${ui("没有匹配的项目")}</p>`;
      }
      field.oninput = filter;
      filter();
    }
    openSheet("sheet-menu");
  }

  function beginDraft(target) {
    closeSheets();
    const base = "draft-" + target.id;
    // Return to a failed or unfinished parallel creation in this project.
    const saved = [...drafts.keys(), ...state.outbox.keys()].find(id =>
      id.startsWith(base + ":") && !state.pending.has(id));
    const draftId = saved || (state.pending.has(base) ? base + ":" + genId() : base);
    history.pushState({ targetId: target.id, draftId }, "");
    openThread(draftId, target);
  }

  async function restoreView(entry) {
    if (entry?.targetId) {
      if (!state.projects.length) await refreshThreads();
      const target = state.projects.find(p => p.id === entry.targetId);
      if (target) return openThread(entry.draftId || "draft-" + target.id, target);
    }
    if (entry?.threadId) {
      openThread(entry.threadId);
      if (!state.threads.length) refreshThreads().then(() => {
        if (state.currentThreadId === entry.threadId) renderThreadHeader();
      });
    } else await enterThreadsView();
  }

  // Thread View
  function firstMessage(job) {
    const text = job?.preview || "";
    const preview = $("first-message");
    preview.classList.toggle("msg-row", !!text);
    paintBots(preview.firstElementChild, text, job?.botSpans);
    preview.classList.toggle("hidden", !text);
  }

  async function openThread(threadId, target = null, sent = null, fromCreation = false) {
    // Creation already moved its draft to the confirmed thread ID.
    if (!fromCreation) saveDraft();
    closeSheets();
    closeImage();
    webPreview.close();
    closeFile();
    closeStream();
    state.currentThreadId = threadId;
    state.snapshot = null;
    const draft = drafts.get(threadId);
    state.files = draft?.files || [];
    renderFiles();
    state.botSpans = cloneBotSpans(draft?.botSpans);
    state.composerText = draft?.text || "";
    state.draftClientMsgId = draft?.messageId || null;
    $("composer-input").value = draft?.text || "";
    showView("thread");
    autoResizeTextarea();
    $("jump-latest").classList.add("hidden");
    $("project-name").textContent = "";
    $("thread-mode-pill").textContent = "";
    $("banner-bridge").classList.add("hidden");
    $("thread-title").textContent = state.threads.find((t) => t.id === threadId)?.title || ui("会话");
    $("history-edge").classList.add("hidden");
    $("retry-older").classList.add("hidden");
    $("timeline-scroll").classList.remove("reading-history");
    $("thread-loading").classList.remove("hidden");
    firstMessage(sent);
    renderOutbox();
    $("load-status").textContent = sent ? ui("已发送，正在连接会话…") : ui("正在读取最近消息…");
    $("retry-thread").classList.add("hidden");
    $("timeline-items").innerHTML = "";
    $("approvals-dock").classList.add("hidden");
    $("queue-inline-section").classList.add("hidden");
    setSseState(ui("连接中…"));
    state.bots = [];
    $("btn-thread-menu").style.visibility = target ? "hidden" : "";
    if (target) {
      const snap = {
        thread: { id: threadId, title: ui("新会话") }, target, mode: "live",
        codexConnected: state.codexConnected, turns: [], approvals: [], queue: [],
        settings: draft?.settings,
      };
      state.sseState = "idle";
      $("sse-state-text").textContent = "";
      applySnapshot(snap);
      $("composer-input").focus();
      try {
        const data = await readWithTimeout("/api/bots");
        if (state.snapshot === snap) {
          state.bots = data.bots || [];
          if (!$("sheet-bots").classList.contains("hidden") && state.mentionTarget) openBotsSheet(state.mentionTarget);
        }
      } catch (_) { /* Plain messages still work without a bot catalog. */ }
      return;
    }
    renderComposer();
    connectThreadStream(threadId);
  }

  function setSseState(label) {
    state.sseState = label;
    $("sse-state-text").textContent = label === ui("已连接") ? "" : label;
  }

  function reportStreamError(error) {
    console.error(ui("无法更新会话"), error.name);
    showToast(ui("会话更新失败，请刷新会话"));
  }

  function applySnapshot(snap) {
    if (!snap || snap.thread?.id !== state.currentThreadId) return;
    const previous = state.snapshot;
    const pinned = !previous || isNearBottom();
    if (previous?.expandedHistory && !previous.invalidCursor && snap.older && snap.turns.length) {
      const first = snap.turns[0];
      const overlap = previous.turns.findIndex(turn => turn.id === first.id);
      if (overlap >= 0) {
        const prior = previous.turns[overlap].items;
        const start = prior.findIndex(item => item.id === first.items[0]?.id);
        if (start > 0) first.items.unshift(...prior.slice(0, start));
        snap.turns.unshift(...previous.turns.slice(0, overlap));
        snap.older = previous.older;
        snap.expandedHistory = true;
      }
    }
    if (previous?.mode === "history" && snap.mode === "history" && !snap.reconnecting) {
      snap.desktop = previous.desktop;
    }
    state.snapshot = snap;
    firstMessage(snap.target && state.pending.get(snap.thread.id));
    state.bots = snap.bots || [];
    $("thread-loading").classList.add("hidden");
    if (previous?.invalidCursor || previous?.older !== snap.older) $("retry-older").classList.add("hidden");
    renderThread(pinned);
    requestAnimationFrame(checkHistory);
  }

  function snapshotPath(id) {
    return "/api/threads/" + encodeURIComponent(id) + "?window=recent";
  }

  function checkHistory() {
    const el = $("timeline-scroll");
    if (!state.snapshot?.older || state.snapshot.invalidCursor || historyRequest || document.hidden || !el.clientHeight) return;
    if (el.scrollTop > 160) {
      $("retry-older").classList.add("hidden");
      return;
    }
    // A page of collapsed tool calls may be too short to scroll. Fill the
    // viewport, but never page through a long conversation on initial open.
    if (el.scrollTop > 0 && el.scrollHeight - el.clientHeight - el.scrollTop <= 1) return;
    if (!$("retry-older").classList.contains("hidden") || !window.getSelection()?.isCollapsed) return;
    loadOlder();
  }

  async function loadOlder() {
    if (state.snapshot?.invalidCursor) {
      $("retry-older").classList.add("hidden");
      connectThreadStream(state.currentThreadId);
      return;
    }
    const before = state.snapshot?.older;
    if (!before || historyRequest) return;
    const threadId = state.currentThreadId;
    const controller = new AbortController();
    historyRequest = controller;
    const current = () => historyRequest === controller && state.currentThreadId === threadId &&
      state.snapshot?.older === before;
    $("retry-older").classList.add("hidden");
    $("history-status").textContent = ui("正在加载…");
    try {
      const page = await readWithTimeout(snapshotPath(threadId) + "&before=" + encodeURIComponent(before), controller);
      if (!current() || !window.getSelection()?.isCollapsed) return;
      if (page.thread?.id !== threadId || page.older === before) throw new Error("Invalid history page");
      const snap = state.snapshot;
      const scroller = $("timeline-scroll");
      // Measure on arrival so a slow request never undoes subsequent gestures.
      const offset = scroller.scrollHeight - scroller.scrollTop;
      const first = snap.turns[0];
      if (first && page.turns.at(-1)?.id === first.id) {
        first.items = [...page.turns.pop().items, ...first.items];
        first.dirty = true;
      }
      snap.turns.unshift(...page.turns);
      snap.expandedHistory = true;
      snap.older = page.older;
      scroller.classList.add("reading-history");
      renderTimeline(false);
      scroller.scrollTop = scroller.scrollHeight - offset;
    } catch (e) {
      if (current()) {
        $("retry-older").classList.remove("hidden");
        if (e.status === 409) {
          state.snapshot.invalidCursor = true;
          showToast(e.message);
        }
      }
    } finally {
      if (historyRequest === controller) {
        historyRequest = null;
        $("history-status").textContent = "";
        requestAnimationFrame(checkHistory);
      }
    }
  }

  function ensureLiveStream(tid) {
    if (tid !== state.currentThreadId || state.eventSource?.joining) return;
    if (state.snapshot?.mode === "live" && state.sseState === ui("已连接")) return;
    connectThreadStream(tid);
  }

  function ready(snap) {
    return !!snap?.codexConnected && !snap.reconnecting;
  }

  function activeSharedTurn(snap) {
    return ready(snap) && snap.mode === "live" ? snap.activeTurnId : null;
  }

  function pauseLiveControls() {
    setSseState(ui("重连中…"));
    if (!state.snapshot) return;
    state.snapshot.reconnecting = true;
    state.snapshot.approvals = [];
    renderThread(false);
  }

  function connectThreadStream(threadId) {
    closeStream();
    if (state.snapshot) pauseLiveControls();
    const es = new EventSource("/api/threads/" + encodeURIComponent(threadId) + "/events?window=recent");
    es.joining = true;
    state.eventSource = es;
    let received = false;
    let reading = false;
    const current = () => es === state.eventSource && state.currentThreadId === threadId;
    // A proxy can hold a streaming response indefinitely. Use a bounded read
    // for the initial view, keeping live controls off until an SSE snapshot.
    async function fallback() {
      if (!current() || received || reading) return;
      reading = true;
      setSseState(ui("正在重连…"));
      try {
        const snap = await readWithTimeout(snapshotPath(threadId));
        if (!current() || received) return;
        applySnapshot({ ...snap, approvals: [], reconnecting: true });
        setSseState(ui("实时连接恢复中…"));
      } catch (err) {
        if (!current() || received) return;
        if (err.status === 403 || err.status === 404) {
          await enterThreadsView();
          showToast(ui("当前会话已不可用"));
          return;
        }
        $("load-status").textContent = ui("连接较慢，暂时无法读取消息");
        $("retry-thread").classList.remove("hidden");
      } finally {
        if (current() && !received) {
          es.close();
          state.retry = setTimeout(() => connectThreadStream(threadId), 3000);
        }
      }
    }
    state.firstFrame = setTimeout(fallback, 4500);

    // A closed EventSource may already have events queued for dispatch.
    // Drop them after navigating or reconnecting, including approval actions.
    function listen(name, handler) {
      es.addEventListener(name, event => {
        if (current()) handler(event);
      });
    }

    listen("error", (ev) => {
      if (ev.data || !current()) return;
      es.close();
      clearTimeout(state.firstFrame);
      pauseLiveControls();
      if (!received) fallback();
      else state.retry = setTimeout(() => connectThreadStream(threadId), 3000);
    });

    listen("snapshot", (ev) => {
      if (!current()) return;
      try {
        const snap = JSON.parse(ev.data);
        if (snap.thread?.id !== threadId) return;
        applySnapshot(snap);
        es.joining = false;
        received = true;
        clearTimeout(state.firstFrame);
        clearTimeout(state.retry);
        setSseState(ui("已连接"));
      } catch (error) { reportStreamError(error); }
    });

    listen("settings_updated", (ev) => {
      if (!current() || !state.snapshot) return;
      state.snapshot.settings = JSON.parse(ev.data);
      renderComposer();
    });

    listen("agent_delta", (ev) => {
      try {
        const d = JSON.parse(ev.data);
        applyAgentDelta(d.turnId, d.itemId, d.delta);
      } catch (error) { reportStreamError(error); }
    });

    listen("desktop_activity", (ev) => {
      try {
        const snap = state.snapshot;
        if (snap?.mode !== "history") return;
        const {activity, serverTime} = JSON.parse(ev.data);
        const finished = snap.desktop && !activity;
        snap.desktop = activity && {...activity,
          since: Date.now() - Math.max(0, serverTime - activity.startedAt) * 1000};
        renderActivity();
        if (finished) refreshCurrentSnapshot();
      } catch (error) { reportStreamError(error); }
    });

    listen("command_output", (ev) => {
      try {
        const data = JSON.parse(ev.data);
        const turn = state.snapshot?.turns.find(t => t.id === data.turnId);
        const item = turn?.items.find(i => i.id === data.itemId);
        if (item?.type !== "commandExecution" || item.status !== "inProgress") return;
        item.outputPreview = data.outputPreview;
        renderActivity();
        const out = [...$("timeline-items").querySelectorAll("[data-command-output]")]
          .find(node => node.dataset.commandOutput === item.id);
        if (out && !window.getSelection()?.containsNode(out, true)) {
          out.textContent = item.outputPreview;
          out.scrollTop = out.scrollHeight;
          out.parentElement.classList.remove("hidden");
        }
      } catch (error) { reportStreamError(error); }
    });

    listen("item_started", (ev) => {
      try {
        const d = JSON.parse(ev.data);
        upsertItem(d.turnId, d.item, true);
      } catch (error) { reportStreamError(error); }
    });

    listen("item_completed", (ev) => {
      try {
        const d = JSON.parse(ev.data);
        upsertItem(d.turnId, d.item);
      } catch (error) { reportStreamError(error); }
    });

    listen("mcp_progress", (ev) => {
      try {
        const data = JSON.parse(ev.data);
        const turn = state.snapshot?.turns.find((t) => t.id === data.turnId);
        const item = turn?.items.find((i) => i.id === data.itemId);
        if (item?.type === "mcpToolCall") {
          item.progress = data.message;
          turn.dirty = true;
          renderTimeline(isNearBottom());
        }
      } catch (error) { reportStreamError(error); }
    });

    listen("turn_started", (ev) => {
      try {
        const d = JSON.parse(ev.data);
        if (!state.snapshot) return;
        const turn = d.turn;
        if (!state.snapshot.turns.some((t) => t.id === turn.id)) {
          state.snapshot.turns.push(turn);
        }
        state.snapshot.activeTurnId = turn.id;
        syncCapabilities();
        renderThread(isNearBottom());
      } catch (error) { reportStreamError(error); }
    });

    listen("turn_completed", (ev) => {
      try {
        const d = JSON.parse(ev.data);
        if (!state.snapshot) return;
        const turn = d.turn;
        const idx = state.snapshot.turns.findIndex((t) => t.id === turn.id);
        if (idx >= 0) {
          // A completion notification often has no items. Keep the streamed
          // messages, replacing only items present in the terminal event.
          const items = state.snapshot.turns[idx].items.slice();
          for (const item of turn.items || []) {
            const pos = items.findIndex((old) => old.id === item.id);
            if (pos === -1) items.push(item);
            else items[pos] = item;
          }
          for (const item of items) {
            if (item.status === "inProgress") item.status = turn.status === "interrupted" ? "interrupted" : "ended";
          }
          state.snapshot.turns[idx] = { ...turn, items };
        } else {
          state.snapshot.turns.push(turn);
        }
        if (state.snapshot.activeTurnId === turn.id) {
          state.snapshot.activeTurnId = null;
        }
        state.snapshot.syncedAt = new Date().toISOString();
        syncCapabilities();
        renderThread(false);
      } catch (error) { reportStreamError(error); }
    });

    listen("thread_status", (ev) => {
      try {
        const d = JSON.parse(ev.data);
        if (!state.snapshot) return;
        if (state.snapshot.thread) {
          state.snapshot.thread.statusType = d.statusType;
        }
        if (d.statusType === "notLoaded") {
          state.snapshot.mode = "history";
          state.snapshot.approvals = [];
          state.snapshot.capabilities = {canContinue: true};
        }
        state.snapshot.activeTurnId = d.activeTurnId || (d.statusType === "active" ? state.snapshot.activeTurnId : null);
        syncCapabilities();
        renderThread(false);
      } catch (error) { reportStreamError(error); }
    });

    listen("queue_updated", (ev) => {
      try {
        const d = JSON.parse(ev.data);
        if (!state.snapshot) return;
        state.snapshot.queue = d.queue || [];
        renderQueue();
      } catch (error) { reportStreamError(error); }
    });

    listen("approval_requested", (ev) => {
      try {
        const app = JSON.parse(ev.data);
        if (!state.snapshot) return;
        state.snapshot.approvals = (state.snapshot.approvals || []).filter(
          (a) => a.requestId !== app.requestId
        );
        state.snapshot.approvals.push(app);
        renderApprovals();
      } catch (error) { reportStreamError(error); }
    });

    listen("approval_resolved", (ev) => {
      try {
        const d = JSON.parse(ev.data);
        if (!state.snapshot) return;
        state.snapshot.approvals = (state.snapshot.approvals || []).filter(
          (a) => a.requestId !== d.requestId
        );
        renderApprovals();

      } catch (error) { reportStreamError(error); }
    });

    listen("bridge_status", (ev) => {
      try {
        const d = JSON.parse(ev.data);
        if (!state.snapshot) return;
        state.snapshot.codexConnected = !!d.codexConnected;
        if (typeof d.connectionEpoch === "number") {
          state.snapshot.connectionEpoch = d.connectionEpoch;
        }
        // A new RPC connection is not yet confirmation of the old turn.
        // The bridge follows with a fresh snapshot. Rejoin if it never arrives.
        pauseLiveControls();
        updateGlobalConnIndicator(d.codexConnected);
        clearTimeout(state.retry);
        if (d.codexConnected) state.retry = setTimeout(() => {
          if (current() && state.snapshot?.reconnecting) connectThreadStream(threadId);
        }, 4500);
      } catch (error) { reportStreamError(error); }
    });

    listen("auth_revoked", (ev) => {
      let msg = ui("此设备配对已被撤销，请重新配对。");
      try {
        msg = JSON.parse(ev.data).message || msg;
      } catch (_) {}
      handleAuthLost(msg);
    });

    listen("error", (ev) => {
      if (ev.data) {
        try {
          const d = JSON.parse(ev.data);
          if (d.message) showToast(d.message, 3500);
        } catch (_) {}
      }
    });
  }

  function syncCapabilities() {
    if (!state.snapshot) return;
    const isLive = state.snapshot.mode === "live";
    const active = !!state.snapshot.activeTurnId;
    state.snapshot.capabilities = {
      ...state.snapshot.capabilities,
      canSteer: isLive && active,
      canStartTurn: isLive && !active,
      canQueue: true,
      canWithdraw: true,
      canApprove: isLive,
      canInterrupt: isLive && active,
    };
  }

  function ensureTurn(turnId) {
    if (!state.snapshot) return null;
    const turns = state.snapshot.turns;
    if (turnId) {
      let t = turns.find((x) => x.id === turnId);
      if (!t) {
        t = { id: turnId, status: "inProgress", items: [] };
        turns.push(t);
      }
      return t;
    }
    if (turns.length === 0) {
      const t = { id: "pending", status: "inProgress", items: [] };
      turns.push(t);
      return t;
    }
    return turns[turns.length - 1];
  }

  function applyAgentDelta(turnId, itemId, delta) {
    if (!state.snapshot || !delta) return;
    const turn = ensureTurn(turnId);
    if (!turn) return;
    let item = turn.items.find((i) => i.id === itemId && i.type === "agentMessage");
    if (!item) {
      item = { id: itemId || genId(), type: "agentMessage", text: "" };
      turn.items.push(item);
    }
    turn.dirty = true;
    item.streaming = true;
    item.text = (item.text || "") + delta;
    if (!state.renderFrame) {
      state.renderFrame = requestAnimationFrame(() => {
        state.renderFrame = null;
        renderTimeline(isNearBottom());
      });
    }
  }

  function upsertItem(turnId, item, started = false) {
    if (!state.snapshot || !item) return;
    const turn = ensureTurn(turnId);
    if (!turn) return;
    turn.dirty = true;
    if (item.type === "userMessage") {
      const id = replyCallId(questionReplies(item.text));
      if (id) (state.snapshot.answered ||= new Set()).add(id);
    }
    if (started && item.type === "commandExecution" && turn.status === "inProgress" &&
        state.snapshot.mode === "live" && !state.snapshot.activeTurnId) {
      state.snapshot.activeTurnId = turnId;
      syncCapabilities();
      renderThreadHeader();
      renderQueue();
      renderComposer();
    }
    const idx = turn.items.findIndex((i) => i.id && i.id === item.id);
    if (idx >= 0) {
      turn.items[idx] = item;
    } else {
      turn.items.push(item);
    }
    renderTimeline(isNearBottom());
  }

  function isNearBottom() {
    const el = $("timeline-scroll");
    return el.scrollHeight - el.scrollTop - el.clientHeight < 120;
  }

  function scrollToBottom() {
    const el = $("timeline-scroll");
    el.scrollTop = el.scrollHeight;
  }

  function renderThread(scrollDown) {
    if (!state.snapshot) return;
    renderThreadHeader();
    renderBanners();
    renderQueue();
    renderApprovals();
    if (scrollDown) requestAnimationFrame(scrollToBottom);
    renderComposer();
  }

  function renderThreadHeader() {
    const snap = state.snapshot;
    if (!snap) return;
    $("thread-title").textContent = snap.thread?.title || state.currentThreadId || ui("会话");
    const project = snap.target || state.threads.find(t => t.id === snap.thread.id)?.project;
    $("project-name").textContent = project?.name || snap.thread?.cwd?.split("/").pop() || "Mac";
    const pill = $("thread-mode-pill");
    if (snap.target || !ready(snap)) {
      pill.textContent = "";
      pill.className = "hidden";
    } else if (snap.mode === "live") {
      pill.className = snap.approvals.length ? "pill pill-history" : "pill pill-live";
      pill.textContent = snap.approvals.some(a => a.kind === "question") ? ui("共享 · 待回复") :
        snap.approvals.length ? ui("共享 · 待审批") : snap.activeTurnId ? ui("共享 · 进行中") : ui("共享");
    } else {
      pill.className = "hidden";
      pill.textContent = "";
    }
  }

  function renderBanners() {
    const snap = state.snapshot;
    if (!snap) return;
    const bridgeEl = $("banner-bridge");
    if (!snap.codexConnected) {
      bridgeEl.textContent = ui("本地 Codex 共享服务暂未连接，审批与实时操作已暂停，重连后将自动刷新。");
      bridgeEl.classList.remove("hidden");
    } else {
      bridgeEl.classList.add("hidden");
    }
  }

  function statusText(status) {
    return ({ ended: ui("已结束"), inProgress: ui("执行中"), completed: ui("已完成"), failed: ui("失败"),
      declined: ui("已拒绝"), interrupted: ui("已中断") })[status] || status;
  }

  // Parse only standalone desktop replies. Render all fields as plain text.
  function questionReplies(text) {
    const match = /^\s*<send_user_message_question_reply>([\s\S]*)<\/send_user_message_question_reply>\s*$/.exec(text || "");
    if (!match) return null;
    try {
      const replies = JSON.parse(match[1]);
      if (Array.isArray(replies) && replies.length && replies.every(r =>
        typeof r?.question === "string" && typeof r.answer === "string")) return replies;
    } catch (_) {}
    return null;
  }

  function replyCallId(replies) {
    try {
      const key = JSON.parse(replies?.[0]?.questionItemId);
      return key[0] === "request_user_input_async" ? key[1] : null;
    } catch (_) { return null; }
  }

  function questionCard(item, turnId, native = false) {
    const id = native ? item.requestId : item.id;
    const body = item.questions.map((q, n) => {
      const choices = q.options.map((o, i) =>
        '<button type="button" class="ask-option" data-index="' + n + '" data-choice="' + i + '">' +
        escapeHtml(o.label) + '</button>').join("");
      const custom = q.other ? '<button type="button" class="ask-option ask-custom" data-index="' + n +
        '">' + ui("填写回答") + '</button>' : "";
      return '<div class="ask-title">' + escapeHtml(q.title) + '</div>' +
        '<div class="ask-buttons">' + choices + custom + '</div>';
    }).join("");
    return '<div class="ask-card" data-ask="' + escapeHtml(id) + '" data-turn-id="' + escapeHtml(turnId || "") +
      '" data-native="' + native + '" data-answered="' + !!item.answered + '">' +
      body + '<div class="ask-status" role="status"></div></div>';
  }

  function syncQuestionCards() {
    const snap = state.snapshot;
    if (!snap) return;
    const cards = $("timeline-items").querySelectorAll(".ask-card");
    if (!cards.length) return;
    const queued = new Set((snap.queue || []).map(entry => replyCallId(questionReplies(entry.text))).filter(Boolean));
    for (const card of cards) {
      const answered = card.dataset.answered === "true" || snap.answered?.has(card.dataset.ask);
      const status = answered ? ui("已回答") : queued.has(card.dataset.ask) ? ui("回答已排队") : "";
      card.classList.toggle("ask-done", !!status);
      const label = card.querySelector(".ask-status");
      if (label.textContent !== status) label.textContent = status;
    }
  }

  function openQuestion(event) {
    const button = event.target.closest(".ask-option");
    if (!button) return;
    const card = button.closest(".ask-card");
    const {ask, turnId, native} = card.dataset;
    const snap = state.snapshot;
    if (!snap?.codexConnected || snap.reconnecting) return showToast(ui("正在重连…"));
    const pending = native === "true";
    const item = pending ? snap.approvals.find(a => a.kind === "question" && a.requestId === ask) :
      snap.turns.find(t => t.id === turnId)?.items.find(i => i.id === ask);
    if (!item?.questions || card.classList.contains("ask-done")) return;
    const selected = [];
    selected[Number(button.dataset.index)] = button.hasAttribute("data-choice") ? Number(button.dataset.choice) : -1;
    answerSheet(item.questions, selected, [], async answers => {
      const tid = snap.thread.id;
      if (tid !== state.currentThreadId) return false;
      const path = "/api/threads/" + encodeURIComponent(tid);
      if (pending) {
        await api(path + "/approvals/" + encodeURIComponent(ask) + "/respond", {
          method: "POST", json: { answers, connectionEpoch: item.connectionEpoch },
        });
        if (tid === state.currentThreadId) {
          state.snapshot.approvals = state.snapshot.approvals.filter(a =>
            a.requestId !== ask || a.connectionEpoch !== item.connectionEpoch);
          renderApprovals();
        }
      } else {
        const res = await api(path + "/answers", {
          method: "POST", json: { turnId, itemId: ask, answers, expectedTurnId: state.snapshot?.activeTurnId },
        });
        if (tid !== state.currentThreadId) return true;
        if (Array.isArray(res.queue)) {
          state.snapshot.queue = res.queue;
          renderQueue();
        } else {
          (state.snapshot.answered ||= new Set()).add(ask);
          syncQuestionCards();
        }
        if (res.disposition === "started" || res.disposition === "busy") ensureLiveStream(tid);
      }
      return true;
    });
  }

  function answerSheet(questions, selected, values, send) {
    openSheet("sheet-menu");
    const area = $("menu-actions-list");
    $("sheet-menu-title").textContent = ui("回答问题");
    area.replaceChildren();
    const submit = document.createElement("button");
    submit.className = "btn btn-primary btn-block ask-submit";
    submit.type = "button";
    submit.textContent = ui("发送回答");
    const answers = questions.map(() => "");
    const update = () => { submit.disabled = answers.some(a => !a.trim()); };
    const inputs = [];
    for (const [n, q] of questions.entries()) {
      const group = document.createElement("div");
      group.className = "ask-fields";
      const title = document.createElement("div");
      title.className = "ask-title";
      title.textContent = q.title;
      group.append(title);
      const input = document.createElement(q.secret ? "input" : "textarea");
      if (q.secret) input.type = "password";
      else input.rows = 2;
      input.autocomplete = "off";
      input.maxLength = 8000;
      input.placeholder = ui("填写回答");
      input.setAttribute("aria-label", q.title);
      const buttons = q.options.map((option, i) => {
        const btn = document.createElement("button");
        btn.type = "button";
        btn.className = "ask-choice";
        btn.textContent = option.label;
        if (option.description) {
          const desc = document.createElement("small");
          desc.textContent = option.description;
          btn.append(desc);
        }
        btn.onclick = () => select(i);
        group.append(btn);
        return btn;
      });
      function select(i) {
        buttons.forEach((b, j) => b.setAttribute("aria-pressed", String(i === j)));
        if (q.options[i]) input.value = "";
        answers[n] = q.options[i]?.label ?? input.value.trim();
        update();
      }
      if (q.other) {
        input.oninput = () => select(-1);
        group.append(input);
        if (values[n]) input.value = values[n];
        inputs[n] = input;
      }
      select(selected[n]);
      area.append(group);
    }
    area.append(submit);
    if (values.length) submit.textContent = ui("保存");
    submit.onclick = async () => {
      if (submit.disabled) return;
      const controls = area.querySelectorAll("button,textarea,input");
      controls.forEach(el => { el.disabled = true; });
      try {
        if (await send([...answers]) && submit.isConnected) closeSheets();
      } catch (error) {
        if (error.status === 409 && submit.isConnected) {
          // A turn may finish while the user fills out a multi-question form.
          // Keep their answers for an explicit retry against the new turn.
          if (error.data?.error !== "stale_turn") closeSheets();
          await refreshCurrentSnapshot();
        }
        if (error.status !== 401) showToast(error.message || ui("发送失败"), 3500);
      } finally {
        controls.forEach(el => { el.disabled = false; });
        update();
      }
    };
    area.scrollTop = 0;
    const focus = selected.indexOf(-1);
    if (!values.length && focus >= 0) inputs[focus]?.focus();
  }

  function userText(item) {
    return (item.text || "").replace(/\[@([^\]\n]+)\]\(plugin:\/\/[^@/\s)]+@righty\)/g, "@$1");
  }

  function renderItemHtml(item, turnId) {
    if (!item) return "";
    const media = { ...item, turnId };
    const pictures = Array.from({ length: item.imageCount || 0 }, (_, i) =>
      thumbnail(mediaPath(media, i), ui("会话图片"))).join("");
    if (item.type === "imageGeneration" || item.type === "imageView") {
      if (item.status === "inProgress") return `<div class="turn-note">${ui("正在生成图片…")}</div>`;
      return pictures || `<div class="turn-note">${ui("图片不可用")}</div>`;
    }
    if (item.type === "userMessage") {
      const replies = questionReplies(item.text);
      media.inlineBots = new Set();
      let message = item.text || "";
      const files = item.files || [];
      for (const file of [...files].reverse()) {
        message = message.split("\n").filter(line =>
          !(line.startsWith("## ") && line.includes("/tmp/codex-remote-attachments/") &&
            line.endsWith("/" + file.name))).join("\n");
        const label = "📎 " + file.name;
        const start = message.lastIndexOf(label);
        if (start >= 0) message = message.slice(0, start) + message.slice(start + label.length);
      }
      if (files.length) message = message.replace(/^# Files mentioned by the user:\s*(?=# My request:|$)/, "");
      const body = replies ? replies.map(r =>
        '<div class="question-reply"><div class="question">' + escapeHtml(r.question) +
        '</div><div class="answer">' + escapeHtml(r.answer) + '</div></div>').join("") :
        renderMarkdown(pictures ? message.replace(/\[(?:本地)?图片\]/g, "").trim() : message.trimEnd(), media);
      const mentionTags = (item.mentions || [])
        .filter(m => !media.inlineBots.has(m.botId))
        .map(
          (m) =>
            `<span class="stage-tag stage-mentioned">${escapeHtml(m.label || `${ui("已发出引用")} @${m.name}`)}</span>`
        )
        .join("");
      return `
        <div class="msg-row user">
          ${pictures}
          <div class="msg-bubble">${body}</div>
          ${files.map(file => fileCard(media, file)).join("")}
          ${mentionTags ? `<div class="mention-tags">${mentionTags}</div>` : ""}
        </div>
      `;
    }
    if (item.type === "agentMessage") {
      if (item.questions?.length) return questionCard(item, turnId);
      // Older bridges and live deltas can still send desktop control messages.
      const text = item.text || "";
      const marker = /^ {0,3}::browser-complete\{title="((?:[^"\\\r\n]|\\.)*)"\}\s*$/.exec(text);
      if (marker || item.browserActivity) {
        const title = item.browserActivity || marker[1].replace(/\\(["\\])/g, "$1");
        const label = /browser access unavailable/i.test(title) ? ui("浏览器不可用") : ui("浏览器 · ") + title;
        return '<div class="turn-note">' + escapeHtml(label) + '</div>';
      }
      const prefix = '::browser-complete{title="';
      if (item.streaming && (prefix.startsWith(text) ||
          (text.startsWith(prefix) && !text.includes("\n") && !text.includes('"}')))) return "";
      return `
        <div class="msg-row assistant">
          <div class="msg-bubble">${renderMarkdown(item.text || "", media)}</div>
        </div>
      `;
    }
    if (item.type === "mcpToolCall") {
      const rs = item.rightyStatus;
      const badge = rs
        ? `<span class="stage-tag stage-${escapeHtml(rs.stage)}">${escapeHtml(ui(rs.label))}</span>`
        : `<span class="stage-tag stage-tool_called">${escapeHtml(statusText(item.status) || ui("已调用"))}</span>`;
      const title = item.server === "cua_repl" ? ui("电脑操作") : rs
        ? `@${rs.botId} · ${item.tool}`
        : `${item.server} · ${item.tool}`;
      const detail = rs?.detail
        ? `<div class="event-card-error">${escapeHtml(rs.detail)}</div>`
        : item.error
        ? `<div class="event-card-error">${escapeHtml(ui(item.error))}</div>`
        : "";
      const runInfo = rs?.workerRunId
        ? `<div class="run-id">${ui("运行")}ID: ${escapeHtml(rs.workerRunId)}</div>`
        : "";
      const preview = item.resultPreview
        ? `<details><summary>${ui("查看返回值")}</summary><div class="event-card-sub">${escapeHtml(item.resultPreview)}</div></details>`
        : "";
      return `
        <div class="event-card">
          <div class="event-card-head">
            <span>${escapeHtml(title)}</span>
            ${badge}
          </div>
          ${item.progress ? `<div class="event-card-sub">${escapeHtml(item.progress)}</div>` : ""}
          ${runInfo}
          ${detail}
          ${preview}
        </div>
      `;
    }
    if (item.type === "commandExecution") {
      const commandStatus = (statusText(item.status) || ui("已结束")) +
        (Number.isInteger(item.exitCode) ? " · " + ui("退出码 ") + item.exitCode : "");
      return `
        <div class="event-card">
          <div class="event-card-head">
            <span>${ui("命令执行")}</span>
            <span class="stage-tag stage-tool_called">${escapeHtml(commandStatus)}</span>
          </div>
          ${item.command ? `<div class="event-card-sub">${escapeHtml(item.command)}</div>` : ""}
          <details class="${item.outputPreview ? "" : "hidden"}"><summary>${ui("查看输出")}</summary>
            <div class="event-card-sub" data-command-output="${escapeHtml(item.id)}">${escapeHtml(item.outputPreview || "")}</div></details>
        </div>
      `;
    }
    if (item.type === "webSearch") return `<div class="event-card">${ui("搜索")}　${escapeHtml(item.query)}</div>`;
    if (item.type === "fileChange") {
      const changes = (item.paths || []).map((path) => {
        const diff = (item.patches || []).find((p) => p.path === path)?.diff;
        const file = item.files?.find(f => f.path === path.replace(/^\.\//, ""));
        const action = file ? '<button type="button" class="file-link chat-link" ' +
          fileAttrs(media, file) + '>' + ui("预览文件") + '</button>' : "";
        if (!diff) return '<p>' + escapeHtml(path) + ' ' + action + '</p>';
        const patch = diff.split("\n").map((line) =>
          `<span class="${line.startsWith("+") ? "added" : line.startsWith("-") ? "removed" : ""}">${escapeHtml(line)}</span>`
        ).join("\n");
        return `<details data-work="${escapeHtml(item.id + path)}"><summary>${escapeHtml(path)}</summary>${action}<pre>${patch}</pre></details>`;
      });
      return `<div class="changes"><strong>${ui("文件变更 ·")} ${Number(item.changeCount)}　${escapeHtml(statusText(item.status))}</strong>${changes.join("")}</div>`;
    }
    if (item.type === "reasoning" && item.text) {
      return `
        <div class="event-card">
          <details class="reasoning-details">
            <summary>${ui("思考摘要")}</summary>
            <p>${escapeHtml(item.text)}</p>
          </details>
        </div>
      `;
    }
    if (item.type === "plan" && item.text) {
      return `
        <div class="event-card">
          <div class="event-card-head"><span>${ui("计划")}</span></div>
          <div class="event-card-sub">${escapeHtml(item.text)}</div>
        </div>
      `;
    }
    return "";
  }

  function renderWork(items, key, durationMs, turnId) {
    if (!items.length) return "";
    const active = state.snapshot.mode === "live" && state.snapshot.codexConnected &&
      state.snapshot.activeTurnId === turnId;
    if (!active) items = items.map(i => i.status === "inProgress" ? {...i, status: "ended"} : i);
    const running = items.some((i) => i.status === "inProgress");
    const command = items.length === 1 && items[0].type === "commandExecution" ? items[0] : null;
    if (command) durationMs = command.durationMs;
    const refused = items.some((i) => i.status === "declined");
    const failed = items.filter((i) => i.status === "failed" || (i.type === "commandExecution" && i.exitCode) || i.rightyStatus?.stage === "bot_failed");
    const failure = failed.length === 1 && ui(failed[0].failureLabel) ||
      (failed.length ? failed.length + ui(" 个步骤失败") : "");
    const pending = state.snapshot.approvals.some((a) => items.some((i) => i.id === a.itemId));
    const title = pending ? ui("等待审批") : running ? ui("正在执行") :
      command?.status === "interrupted" ? ui("已中断") : command?.status === "ended" ? ui("已结束") :
      command && failure && Number.isInteger(command.exitCode) ? ui("失败") + " · " + ui("退出码 ") + command.exitCode :
      failure ? failure : refused ? ui("命令已拒绝") :
      items.length === 1 && items[0].rightyStatus ? ui(items[0].rightyStatus.label) :
      items.length === 1 && items[0].type === "imageView" ? ui("查看了图片") :
      items.length === 1 && items[0].type === "commandExecution" ? ui("运行了 1 条命令") : `${items.length} ${ui("个工作步骤")}`;
    const timing = !running && !refused && durationMs >= 1000 ? " · " + Math.round(durationMs / 1000) + ui(" 秒") : "";
    const html = items.map(item => renderItemHtml(item, turnId)).join("");
    if (!html) return "";
    return `<details class="work" data-work="${escapeHtml(key)}"><summary>
      ${icon("m4 6 6 6-6 6m10 0h6")}${escapeHtml(title + timing)}${icon("m9 6 6 6-6 6", 15)}
    </summary>${html}</details>`;
  }

  function turnHtml(turn, live) {
    const chunks = [];
    let work = [];
    let part = 0;
    function flush() {
      chunks.push(renderWork(work, turn.id + "-" + part++, turn.durationMs, turn.id));
      work = [];
    }
    for (const item of turn.items || []) {
      if (["userMessage", "agentMessage", "plan", "fileChange", "imageGeneration"].includes(item.type)) {
        flush();
        chunks.push(renderItemHtml(item, turn.id));
      } else work.push(item);
    }
    flush();
    if (live && turn.status === "failed") {
      chunks.push(`<div class="turn-error">${escapeHtml(turn.error?.message || ui("本轮执行失败"))}</div>`);
    } else if (live && turn.status === "interrupted") {
      chunks.push(`<div class="turn-note">${ui("本轮已中断")}</div>`);
    }
    return chunks.join("");
  }

  function renderTurn(row, html) {
    if (!row.querySelector(".photo")) {
      row.innerHTML = html;
      return;
    }
    // Keep loaded and in-flight images across deltas. Parsing in a template
    // prevents the browser from fetching replacements before reconciliation.
    const template = document.createElement("template");
    template.innerHTML = html;
    const content = document.adoptNode(template.content);
    const existing = new Map();
    for (const photo of row.querySelectorAll(".photo")) {
      const key = photo.dataset.retry || photo.querySelector("img")?.getAttribute("src");
      if (!existing.has(key)) existing.set(key, []);
      existing.get(key).push(photo);
    }
    for (const photo of content.querySelectorAll(".photo")) {
      const img = photo.querySelector("img");
      const previous = existing.get(img.getAttribute("src"))?.shift();
      if (!previous) continue;
      if (!previous.dataset.retry) previous.querySelector("img").alt = img.alt;
      photo.replaceWith(previous);
    }
    row.replaceChildren(content);
  }

  // Replacing a selected message dismisses the native Android/iOS copy menu.
  let selectionDeferred = false;
  document.addEventListener("selectionchange", () => {
    if (!window.getSelection()?.isCollapsed) return;
    if (state.snapshot?.older) requestAnimationFrame(checkHistory);
    if (!selectionDeferred) return;
    selectionDeferred = false;
    renderTimeline(false);
  });

  function renderActivity() {
    const snap = state.snapshot;
    const dock = $("activity");
    const desktop = snap?.desktop;
    const turn = snap?.turns.find(t => t.id === snap.activeTurnId);
    const commands = turn?.items.filter(i => i.type === "commandExecution" && i.status === "inProgress") || [];
    const command = commands.at(-1);
    const visible = snap?.codexConnected && !snap.reconnecting && !snap.approvals.length &&
      (desktop || (snap.mode === "live" && snap.activeTurnId));
    clearInterval(activityTimer);
    dock.classList.toggle("hidden", !visible);
    if (!visible) return;
    const waiting = desktop?.stage === "waiting";
    dock.classList.toggle("waiting", waiting);
    let label = ui("正在处理…"), line = "", output = "", since;
    if (desktop) {
      label = waiting ? ui("等待桌面端更新") : desktop.stage === "command" ?
        ui("桌面端正在执行") : ui("桌面端正在处理");
      if (!waiting) since = desktop.since;
      if (desktop.lastCommandAt) output = ui("上次执行结束于 ") +
        new Date(desktop.lastCommandAt * 1000).toLocaleTimeString();
    } else if (command) {
      label = commands.length > 1 ? commands.length + ui(" 条命令运行中") : ui("正在运行命令");
      line = (command.command || "").trim().replace(/\s+/g, " ");
      output = (command.outputPreview || "").trim().split(/[\r\n]+/).at(-1) || ui("等待输出…");
      since = command.since ??= Date.now() - (command.elapsedMs || 0);
    } else if (turn) {
      since = turn.since ??= Date.now();
    }
    for (const [id, value] of [["activity-label", label], ["activity-command", line], ["activity-output", output]]) {
      if ($(id).textContent !== value) $(id).textContent = value;
    }
    const tick = () => {
      const seconds = Math.max(0, Math.floor((Date.now() - since) / 1000));
      $("activity-time").textContent = since == null ? "" :
        Math.floor(seconds / 60) + ":" + String(seconds % 60).padStart(2, "0");
    };
    tick();
    if (since != null) activityTimer = setInterval(tick, 1000);
  }

  function renderTimeline(scrollDown) {
    const snap = state.snapshot;
    if (!snap) return;
    $("history-edge").classList.toggle("hidden", !snap.older);
    const timeline = $("timeline-items");
    const selection = window.getSelection();
    const selected = selection && !selection.isCollapsed && selection.rangeCount
      ? selection.getRangeAt(0) : null;
    if (selected?.intersectsNode(timeline)) scrollDown = false;
    const turns = snap.turns || [];
    // Keep older turns mounted when streaming, preserving open details and selections.
    let index = 0;
    for (const turn of turns) {
      let row = timeline.children[index++];
      if (!row || row.dataset.turn !== turn.id) {
        const fresh = document.createElement("section");
        fresh.className = "turn";
        fresh.dataset.turn = turn.id;
        if (row) timeline.insertBefore(fresh, row);
        else timeline.appendChild(fresh);
        row = fresh;
      }
      if (row.turn === turn && row.mode === snap.mode && !turn.dirty) continue;
      if (row.turn && selected?.intersectsNode(row)) {
        selectionDeferred = true;
        continue;
      }
      const expanded = new Set([...row.querySelectorAll("details[open]")].map((el) => el.dataset.work));
      renderTurn(row, turnHtml(turn, snap.mode === "live"));
      for (const el of row.querySelectorAll("details[data-work]")) {
        if (expanded.has(el.dataset.work)) el.open = true;
      }
      row.turn = turn;
      row.mode = snap.mode;
      turn.dirty = false;
    }
    while (timeline.children.length > index) timeline.lastElementChild.remove();
    syncQuestionCards();
    renderOutbox();
    renderActivity();
    if (!turns.length && !snap.activeTurnId) {
      const note = document.createElement("div");
      note.className = "turn-note";
      if (snap.target) {
        note.className = "new-conversation";
        note.innerHTML = `<img src="/righty.svg" alt="" width="44" height="44"><h2>${ui("想做点什么？")}</h2>` +
          '<span>' + folderIcon() + escapeHtml(snap.target.name) + '</span>';
      } else note.textContent = ui("暂无消息");
      timeline.appendChild(note);
    }
    if (scrollDown) requestAnimationFrame(scrollToBottom);
    else requestAnimationFrame(updateJump);
  }

  function updateJump() {
    $("jump-latest").classList.toggle("hidden", isNearBottom());
  }

  async function copyCode(button) {
    const target = button.closest(".code-block")?.querySelector("code");
    if (!target) return;
    try {
      await navigator.clipboard.writeText(target.innerText);
      button.innerHTML = icon("m4 12 5 5L20 6");
      setTimeout(() => { button.innerHTML = copyIcon(); }, 1800);
    } catch {
      const range = document.createRange();
      range.selectNodeContents(target);
      const selection = window.getSelection();
      selection.removeAllRanges();
      selection.addRange(range);
      showToast(ui("已选中文字，请长按复制"));
    }
  }

  function copyIcon() {
    return icon("M8 8h12v13H8zM4 16H3V3h12v1", 17);
  }

  const queueActions = new Set();

  function renderQueue() {
    const snap = state.snapshot;
    renderOutbox();
    syncQuestionCards();
    const queue = snap?.queue || [];
    clearTimeout(state.queueRefresh);
    // The owning server may consume a history queue without notifying us.
    if (snap?.mode === "history" && queue.length && ready(snap)) {
      state.queueRefresh = setTimeout(async () => {
        if (state.snapshot !== snap || document.hidden) return;
        await refreshCurrentSnapshot();
        if (state.snapshot === snap) renderQueue();
      }, 6000);
    }
    $("queue-inline-section").classList.toggle("hidden", queue.length === 0);
    $("queue-count").textContent = String(queue.length);
    const list = $("queue-items-list");
    const tid = state.currentThreadId;
    $("queue-label").textContent = snap?.mode === "history" ? ui("等待 Mac 处理") : ui("等待处理");
    const turn = snap?.capabilities?.canSteer !== false && activeSharedTurn(snap);
    list.replaceChildren();
    for (const item of queue) {
      const row = document.createElement("div");
      row.className = "queue-card";
      row.innerHTML = '<div class="queue-card-text"></div><div class="queue-actions"></div>';
      const answer = questionReplies(item.text)?.map(r => r.answer).join(" · ");
      const text = userText(item);
      if (answer || !text) row.firstChild.textContent = answer || ui("图片消息");
      else paintBots(row.firstChild, text, item.editMentions);
      function action(label, kind, handler) {
        const btn = document.createElement("button");
        btn.className = kind + "-btn";
        btn.type = "button";
        btn.textContent = label;
        btn.disabled = !ready(snap) || queueActions.has(tid);
        btn.onclick = handler;
        row.lastChild.append(btn);
      }
      action(ui("撤回"), "withdraw", () => changeQueue(tid, item, "withdraw"));
      action(ui("编辑"), "edit", () => {
        if (item.editText == null) return showToast(item.revision ? ui("该消息含特殊内容，无法直接编辑") : ui("请先升级 Mac 桥接"));
        editQueued(tid, item);
      });
      if (turn && !item.mentions?.some(m => m.isRighty)) action(ui("插话"), "steer", () => {
        if (!item.revision) return showToast(ui("请先升级 Mac 桥接"));
        changeQueue(tid, item, "steer", { expectedTurnId: turn });
      });
      list.append(row);
    }
  }

  function editQueued(tid, item) {
    const replies = questionReplies(item.editText);
    if (replies) {
      const id = replyCallId(replies);
      const questions = state.snapshot.turns.flatMap(t => t.items).find(i => i.id === id)?.questions;
      const fields = replies.map((r, n) => questions?.[n] || {title:r.question, options:[], other:true});
      const choices = fields.map((q, n) => q.options.findIndex(o => o.label === replies[n].answer));
      return answerSheet(fields, choices, replies.map(r => r.answer), answers => {
        const body = JSON.stringify(replies.map((r,n) => ({...r, answer:answers[n]}))).replace(/</g, "\\u003c");
        const text = "<send_user_message_question_reply>\n" + body + "\n</send_user_message_question_reply>";
        return changeQueue(tid, item, "edit", {text});
      });
    }
    $("sheet-menu-title").textContent = ui("编辑排队消息");
    const area = $("menu-actions-list");
    area.innerHTML = `<textarea id="queue-edit" rows="4" aria-label="${ui("排队消息正文")}"></textarea>` +
      `<p class="sheet-tip">${ui("保存后保留原排队位置和附件。")}</p>` +
      `<button type="button" class="btn btn-block" id="queue-save">${ui("保存")}</button>`;
    const input = $("queue-edit"), save = $("queue-save");
    const paintQueueBots = botEditor(input);
    const initialSpans = cloneBotSpans(item.editMentions);
    let editSpans = initialSpans;
    let prevText = item.editText;
    input.value = item.editText;
    const syncSave = () => {
      paintQueueBots(editSpans);
      save.disabled = !input.value.trim() || (input.value === item.editText && botSpansEqual(editSpans, initialSpans));
    };
    const triggerQueueBot = (event) => {
      const target = event.target;
      const at = target.selectionStart - 1;
      if (!target.readOnly && (event.data === "@" || event.data === "＠") &&
          target.value[at] === event.data &&
          $("sheet-bots").classList.contains("hidden")) {
        openBotsSheet({
          input,
          at,
          restoreMenu: true,
          getSpans: () => editSpans,
          setSpans: (next) => { editSpans = next; },
          onAfterInsert: (text) => {
            prevText = text;
            syncSave();
          },
        });
      }
    };
    input.addEventListener("compositionend", triggerQueueBot);
    input.oninput = (event) => {
      editSpans = syncBotSpans(prevText, input.value, editSpans, input.selectionStart);
      prevText = input.value;
      syncSave();
      if (event && !event.isComposing && event.inputType !== "insertFromPaste") triggerQueueBot(event);
    };
    syncSave();
    save.onclick = async () => {
      if (save.disabled || state.currentThreadId !== tid) return;
      save.disabled = input.readOnly = true;
      const raw = input.value;
      const text = raw.trim();
      const offset = raw.length - raw.trimStart().length;
      const shifted = editSpans
        .map((m) => ({ ...m, start: m.start - offset }))
        .filter((m) => m.start >= 0 && text.startsWith(m.token, m.start));
      const payload = botInput(text, shifted);
      const saved = await changeQueue(tid, item, "edit", {
        text: payload.text,
        botIds: payload.botIds || [],
      });
      if (saved && input.isConnected && state.currentThreadId === tid) closeSheets();
      input.readOnly = false;
      syncSave();
    };
    openSheet("sheet-menu");
    input.focus();
  }

  function renderApprovals() {
    const snap = state.snapshot;
    const dock = $("approvals-dock");
    const atBottom = isNearBottom();
    const list = snap?.mode === "live" && ready(snap) ? snap.approvals || [] : [];
    dock.classList.toggle("hidden", list.length === 0);
    if (snap) {
      if (snap.turns.length) snap.turns[snap.turns.length - 1].dirty = true;
      renderThreadHeader();
      renderTimeline(atBottom);
    }
    dock.innerHTML = list
      .map((app) => {
        if (app.kind === "question" && app.questions?.length) return questionCard(app, app.turnId, true);
        const opts = (app.options || [])
          .map((opt) => {
            const cls =
              opt.style === "primary"
                ? "btn-primary"
                : opt.style === "danger"
                ? "btn-danger"
                : "btn-secondary";
            return `
              <button
                type="button"
                class="btn ${cls} approval-opt-btn"
                data-req-id="${escapeHtml(app.requestId)}"
                data-opt-id="${escapeHtml(opt.id)}"
                data-epoch="${escapeHtml(app.connectionEpoch)}"
                ${app.responded ? "disabled" : ""}
              >${escapeHtml(ui(opt.label))}</button>
            `;
          })
          .join("");
        return `
          <div class="approval-card">
            <div class="approval-title">
              <span>${escapeHtml(ui(app.title) || ui("待审批请求"))}</span>
              <span class="pill pill-danger">${ui("需确认")}</span>
            </div>
            ${app.cwd ? `<div class="approval-meta">${ui("目录：")}${escapeHtml(app.cwd)}</div>` : ""}
            ${app.reason ? `<div class="approval-meta">${ui("说明：")}${escapeHtml(app.reason)}</div>` : ""}
            ${app.grantRoot ? `<div class="approval-meta">${ui("写入范围：")}${escapeHtml(app.grantRoot)}</div>` : ""}
            ${app.command ? `<div class="approval-cmd">${escapeHtml(app.command)}</div>` : ""}
            ${app.permissionsPreview ? `<div class="approval-cmd">${escapeHtml(app.permissionsPreview)}</div>` : ""}
            <div class="approval-options">${opts || ui("请在 Mac 上处理此请求")}</div>
          </div>
        `;
      })
      .join("");

    for (const btn of document.querySelectorAll(".approval-opt-btn")) {
      btn.addEventListener("click", () => {
        const reqId = btn.getAttribute("data-req-id");
        const optId = btn.getAttribute("data-opt-id");
        const epoch = Number(btn.getAttribute("data-epoch"));
        if (/^(execpolicy_|netpolicy_|accept_session|grant_session)/.test(optId) &&
            !confirm(ui("这项授权会持续生效。确认选择「") + btn.textContent.trim() + ui("」？"))) return;
        respondApproval(reqId, optId, epoch);
      });
    }
  }

  // Drafts live only in this tab, never on disk or in the URL.
  const drafts = new Map();
  const pendingModels = new Map();
  const icon = (d, size = 18) => `<svg aria-hidden="true" width="${size}" height="${size}" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linejoin="round" stroke-linecap="round"><path d="${d}"/></svg>`;

  function saveDraft() {
    const id = state.currentThreadId;
    if (!id) return;
    const text = $("composer-input").value;
    if (text || state.files.length || state.snapshot?.target && state.snapshot.settings) {
      drafts.set(id, { text, files: state.files, botSpans: cloneBotSpans(state.botSpans), settings: state.snapshot?.target && state.snapshot.settings, messageId: state.draftClientMsgId });
    } else drafts.delete(id);
  }

  const effortNames = { none: "不启用", minimal: "最小", low: "低", medium: "中", high: "高", xhigh: "超高", max: "最高" };

  // The preview stays in the paired WebView. Its URL carries only item IDs,
  // never a client-selected Mac path. Late responses cannot reopen the viewer.
  let viewer = null;
  function clearFilePage() {
    viewer?.request?.abort();
    if (viewer?.url) {
      URL.revokeObjectURL(viewer.url);
      viewer.url = null;
    }
    $("file-body").replaceChildren();
    $("file-body").className = "";
    $("file-mode").classList.add("hidden");
    $("file-download").classList.add("hidden");
    $("file-pages").classList.add("hidden");
  }

  function closeFile(navigate = false) {
    if (!viewer) return;
    // Let popstate dismiss the preview without restoring the thread from
    // scratch (which would discard the unsent draft and scroll position).
    if (navigate && history.state?.filePreview) {
      history.back();
      return;
    }
    const trigger = viewer.trigger;
    clearFilePage();
    viewer = null;
    $("file-viewer").classList.add("hidden");
    $("view-thread").removeAttribute("inert");
    $("file-title").textContent = $("file-info").textContent = "";
    if (trigger.isConnected && trigger.offsetParent) trigger.focus({preventScroll:true});
  }

  function openFile(trigger) {
    closeSheets();
    $("composer-input").blur();
    const {turn, item, file, name, line} = trigger.dataset;
    const tid = state.currentThreadId;
    viewer = {tid, turn, item, ref:file, name, line:Number(line), trigger};
    if (!android) {
      try { history.pushState({...history.state, filePreview:true}, ""); } catch (_) {}
    }
    $("view-thread").setAttribute("inert", "");
    $("file-viewer").classList.remove("hidden");
    $("file-title").textContent = name;
    $("file-close").focus({preventScroll:true});
    loadFilePage(1);
  }

  function fileNotice(text) {
    const notice = document.createElement("div");
    notice.className = "file-notice";
    notice.textContent = text;
    $("file-body").append(notice);
    return notice;
  }

  function showFileContent(data) {
    const body = $("file-body"), mode = $("file-mode");
    body.replaceChildren();
    const {kind, rows} = data;
    const source = kind === "markdown" && viewer.switched;
    const text = source ? data.source ?? data.text : data.text;
    body.className = "file-" + kind;
    body.scrollTop = body.scrollLeft = 0;
    mode.classList.toggle("hidden", !["markdown", "code", "image"].includes(kind));
    mode.textContent = kind === "markdown" ? ui(source ? "查看预览" : "查看源码") :
      kind === "image" ? ui(viewer.switched ? "适宽" : "放大") :
      ui(viewer.switched ? "不换行" : "自动换行");
    if (kind === "image") {
      const img = document.createElement("img");
      img.alt = viewer.name;
      const current = viewer;
      current.imageReady = false;
      $("file-download").classList.toggle("hidden", !/\.(png|jpe?g|gif|webp)$/i.test(viewer.name));
      updateDownloadButtons();
      img.onload = () => {
        if (viewer === current && body.contains(img)) {
          current.imageReady = true;
          updateDownloadButtons();
        }
      };
      img.src = viewer.url;
      img.onerror = () => {
        if (body.contains(img)) {
          img.remove();
          fileNotice(ui("无法预览此文件"));
        }
      };
      if (viewer.switched) body.classList.add("zoomed");
      body.append(img);
    } else if (kind === "table" && rows?.length) {
      body.classList.add("table-scroll");
      const table = document.createElement("table");
      const width = Math.max(...rows.map(row => row.length));
      for (const [n, values] of rows.entries()) {
        const tr = table.insertRow();
        for (let i = 0; i < width; i++) {
          const cell = document.createElement(n ? "td" : "th");
          cell.textContent = values[i] || "";
          tr.append(cell);
        }
      }
      body.append(table);
    } else if (viewer.framePath && !source) {
      body.className = "file-html";
      const frame = document.createElement("iframe");
      frame.title = viewer.name;
      frame.setAttribute("sandbox", "");
      frame.referrerPolicy = "no-referrer";
      frame.src = viewer.framePath;
      body.append(frame);
    } else if (!text) fileNotice(ui("此页没有可显示的内容"));
    else if (kind === "markdown" && !source) {
      const doc = document.createElement("article");
      doc.className = "msg-bubble";
      doc.innerHTML = renderMarkdown(text, {preview:true});
      body.append(doc);
    } else if (kind === "code" || source) {
      body.className = "file-code";
      if (source || viewer.switched) body.classList.add("wrap-code");
      const lines = text.split(/\r?\n/, 10001);
      const pre = document.createElement("pre");
      for (const [i, line] of lines.slice(0, 10000).entries()) {
        const row = document.createElement("span");
        row.dataset.number = String(i + 1);
        if (viewer.line === i + 1) row.className = "marked-line";
        row.textContent = line + "\n";
        pre.append(row);
      }
      body.append(pre);
      const marked = pre.querySelector(".marked-line");
      if (marked) body.scrollTop = marked.offsetTop - body.clientHeight / 3;
      if (lines.length > 10000) data.truncated = true;
    } else {
      const doc = document.createElement("article");
      doc.textContent = text;
      body.append(doc);
    }
    if (data.truncated) fileNotice(ui("仅显示部分内容"));
  }

  async function loadFilePage(page) {
    clearFilePage();
    const current = viewer;
    const {tid, turn, item, ref, name} = current;
    const controller = current.request = new AbortController();
    const timer = setTimeout(() => controller.abort(), 30000);
    const valid = () => viewer === current && controller === current.request && state.currentThreadId === tid;
    const ext = name.split(".").pop().toUpperCase();
    current.page = page;
    current.data = null;
    current.switched = false;
    $("file-info").textContent = ext;
    fileNotice(ui("文件预览加载中…"));
    try {
      const params = new URLSearchParams({turn, item, ref, page});
      const path = "/api/threads/" + encodeURIComponent(tid) + "/file?" + params;
      const data = await api(path, {file:true, signal:controller.signal});
      if (!valid()) return;
      current.framePath = data.kind === "markdown" && typeof data.source === "string" &&
        /^(HTML|HTM)$/.test(ext) ? path + "&render=html" : null;
      if (data.blob) current.url = URL.createObjectURL(data.blob);
      const size = data.size < 1024 ? data.size + " B" : data.size < 1048576 ?
        Math.ceil(data.size / 1024) + " KB" : (data.size / 1048576).toFixed(1) + " MB";
      $("file-info").textContent = [ext, size, data.office && ui("文本预览"), data.title].filter(Boolean).join(" · ");
      current.data = data;
      current.switched = data.kind === "markdown" && current.line > 0;
      showFileContent(data);
      if (data.pages > 1) {
        $("file-pages").classList.remove("hidden");
        $("file-page").textContent = page + " / " + data.pages;
        $("file-prev").textContent = ui(ext === "XLSX" ? "上一个工作表" : "上一页");
        $("file-next").textContent = ui(ext === "XLSX" ? "下一个工作表" : "下一页");
        $("file-prev").disabled = page <= 1;
        $("file-next").disabled = page >= data.pages;
      }
    } catch (error) {
      if (!valid()) return;
      clearFilePage();
      const notice = fileNotice(error.data?.message || ui("无法预览此文件"));
      const retry = document.createElement("button");
      retry.textContent = ui("重试预览");
      retry.onclick = () => loadFilePage(page);
      notice.append(retry);
      if (page > 1) {
        const back = document.createElement("button");
        back.textContent = ui("上一页");
        back.onclick = () => loadFilePage(page - 1);
        notice.append(back);
      }
    } finally { clearTimeout(timer); }
  }

  const downloadIcon = icon("M12 3v12m-5-5 5 5 5-5M4 15v4a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2v-4", 21);
  let fullImage = null, savingImage = false;

  function updateDownloadButtons() {
    for (const id of ["image-download", "file-download"]) {
      const button = $(id);
      button.disabled = savingImage || (id === "image-download" ? !fullImage?.ready : !viewer?.imageReady);
      button.setAttribute("aria-busy", String(savingImage));
      button.innerHTML = savingImage ? icon("M21 12a9 9 0 1 1-9-9", 21) : downloadIcon;
    }
  }

  function imageName(name, type) {
    const suffix = {"image/png":"png", "image/jpeg":"jpg", "image/webp":"webp", "image/gif":"gif"}[type];
    if (!suffix) throw new Error();
    const stem = (name || "").replace(/^.*[\\/]/, "").replace(/\.(png|jpe?g|webp|gif)$/i, "")
      .replace(/[^\p{L}\p{N} _-]/gu, "_").trim().slice(0, 54);
    return (stem || "Righty-" + Date.now()) + "." + suffix;
  }

  // A gesture opens a one-use channel to the top-level packaged page. Send
  // original bytes in bounded chunks, with one read per native acknowledgement.
  function saveToAndroid(blob, name, external) {
    return new Promise((resolve, reject) => {
      const id = genId();
      let port, timer, offset = 0;
      function finish(result) {
        clearTimeout(timer);
        window.removeEventListener("message", receive);
        port?.close();
        if (result === "album" || result === "file" || result === "cancel") resolve(result);
        else reject(new Error());
      }
      function receive(event) {
        if (event.source || event.data !== "righty-image:" + id || !event.ports?.length) return;
        window.removeEventListener("message", receive);
        clearTimeout(timer);
        port = event.ports[0];
        timer = setTimeout(() => finish("timeout"), 180000);
        port.onmessage = ({data}) => {
          if (data !== "next") return finish(data);
          if (!blob || offset >= blob.size) return finish("error");
          const reader = new FileReader();
          const part = blob.slice(offset, offset + 192 * 1024);
          offset += part.size;
          reader.onload = () => port.postMessage(reader.result.split(",")[1]);
          reader.onerror = () => { port.postMessage("error"); finish("error"); };
          reader.readAsDataURL(part);
        };
        port.postMessage(JSON.stringify(external ? {external} : {name, size:blob.size}));
      }
      window.addEventListener("message", receive);
      timer = setTimeout(() => finish("timeout"), 7000);
      location.href = "righty://save-image/" + id;
    });
  }

  async function downloadImage(blob, name, external) {
    const current = fullImage || viewer;
    if (savingImage || !current || performance.now() < current.saveAgainAfter) return;
    savingImage = true;
    updateDownloadButtons();
    try {
      if (blob && (!blob.size || blob.size > 20 * 1024 * 1024)) throw new Error();
      const filename = blob ? imageName(name, blob.type) : "";
      if (android) {
        const result = await saveToAndroid(blob, filename, external);
        if (result !== "cancel") {
          current.saveAgainAfter = performance.now() + 1000;
          showToast(ui(result === "album" ? "已保存到相册" : "图片已保存"));
        }
      } else if (external) {
        // Browsers ignore download on cross-origin URLs. Keep pairing cookies
        // and the referring chat out of the external image request.
        showToast(ui("请在浏览器中长按图片保存"));
        window.open(external, "_blank", "noopener,noreferrer");
      } else {
        const a = document.createElement("a");
        a.download = filename;
        const url = a.href = URL.createObjectURL(blob);
        document.body.append(a);
        a.click();
        a.remove();
        setTimeout(() => URL.revokeObjectURL(url), 30000);
        current.saveAgainAfter = performance.now() + 1000;
        showToast(ui("已开始下载"));
      }
    } catch (_) {
      showToast(ui("保存失败，请重试"));
    } finally {
      savingImage = false;
      updateDownloadButtons();
    }
  }

  async function showImage(src, file) {
    closeImage();
    const img = $("image-full");
    const current = fullImage = {controller:new AbortController(), blob:file, name:file?.name};
    const loading = $("image-loading");
    loading.textContent = ui("文件预览加载中…");
    loading.classList.remove("hidden");
    $("image-viewer").classList.remove("hidden");
    $("image-close").focus();
    img.onload = () => {
      if (fullImage !== current) return;
      loading.classList.add("hidden");
      current.ready = !!(current.blob || current.external);
      updateDownloadButtons();
    };
    img.onerror = () => {
      if (fullImage === current) loading.textContent = ui("图片不可用");
    };
    updateDownloadButtons();
    if (!file) {
      const url = new URL(src, location.href);
      if (url.origin === location.origin && url.pathname.startsWith("/api/threads/")) {
        const timer = setTimeout(() => current.controller.abort(), 30000);
        try {
          const result = await api(url.pathname + url.search, {file:true, signal:current.controller.signal});
          if (current !== fullImage) return;
          if (!result.blob) throw new Error();
          current.blob = result.blob;
          src = current.url = URL.createObjectURL(current.blob);
        } catch (_) {
          if (current !== fullImage) return;
          // The browser may still have a usable cached image.
        } finally {
          clearTimeout(timer);
        }
      } else if (url.protocol === "https:" && url.origin !== location.origin) {
        current.external = safeLink(url.href);
      }
    }
    img.src = src;
  }

  function closeImage() {
    fullImage?.controller.abort();
    if (fullImage?.url) URL.revokeObjectURL(fullImage.url);
    fullImage = null;
    const img = $("image-full");
    img.onload = img.onerror = null;
    $("image-viewer").classList.add("hidden");
    img.removeAttribute("src");
  }

  function renderFiles() {
    const tray = $("file-tray");
    tray.replaceChildren();
    tray.classList.toggle("hidden", !state.files.length);
    for (const entry of state.files) {
      const chip = document.createElement("div");
      chip.className = "file-chip";
      const file = entry.file;
      if (entry.preview) {
        chip.innerHTML = thumbnail(entry.preview, file.name);
        chip.querySelector("button").onclick = () => showImage(entry.preview, file);
      } else {
        chip.innerHTML = icon("M5 3h9l5 5v13H5zM14 3v6h5M9 13h6m-6 4h4", 25) +
          "<span>" + escapeHtml(file.name) + "<small>" + Math.ceil(file.size / 1024) + " KB</small></span>";
      }
      const remove = document.createElement("button");
      remove.className = "remove-file";
      remove.type = "button";
      remove.textContent = "×";
      remove.setAttribute("aria-label", ui("移除 ") + file.name);
      remove.onclick = () => {
        if (state.unconfirmed.has(state.draftClientMsgId)) return;
        releaseFiles([entry]);
        state.files = state.files.filter(f => f !== entry);
        state.draftClientMsgId = null;
        renderFiles();
        renderComposer();
      };
      chip.append(remove);
      tray.append(chip);
    }
  }

  function releaseFiles(entries) {
    for (const entry of entries || []) if (entry.preview) URL.revokeObjectURL(entry.preview);
  }

  function selectFiles(list) {
    const files = Array.from(list);
    if (!files.length || state.unconfirmed.has(state.draftClientMsgId)) return;
    if (state.files.length + files.length > 6) return showToast(ui("每次最多发送 6 个附件"));
    if (files.some(f => !f.size || f.size > 20 * 1024 * 1024)) return showToast(ui("请选择非空文件，每个不超过 20 MB"));
    const total = [...state.files.map(x => x.file), ...files].reduce((sum, f) => sum + f.size, 0);
    if (total > 40 * 1024 * 1024) return showToast(ui("附件总大小不能超过 40 MB"));
    for (const file of files) {
      const image = /^image\/(png|jpeg|webp|gif)$/i.test(file.type);
      state.files.push({ file, preview: image ? URL.createObjectURL(file) : null });
    }
    state.draftClientMsgId = null;
    renderFiles();
    renderComposer();
  }

  function sendingStatus(tid, label) {
    const job = state.pending.get(tid);
    if (!job) return;
    job.label = label;
    if (tid === state.currentThreadId) {
      if (job.target) $("upload-status").textContent = label;
      else renderOutbox();
    }
  }

  async function uploadFiles(entries, tid) {
    const session = state.device;
    const ids = [];
    for (const entry of entries) {
      if (session !== state.device || !session) throw new Error(ui("设备已退出"));
      sendingStatus(tid, ui("正在上传 ") + (ids.length + 1) + " / " + entries.length);
      if (!entry.id) {
        const controller = new AbortController();
        const timer = setTimeout(() => controller.abort(), 125000);
        try {
          const result = await api("/api/attachments", {
            method: "POST", body: entry.file, signal: controller.signal,
            headers: { "X-File-Name": encodeURIComponent(entry.file.name), "Content-Type": "application/octet-stream" },
          });
          if (!result?.id) throw new Error(ui("请更新 Mac 端的 Righty"));
          entry.id = result.id;
        } finally { clearTimeout(timer); }
      }
      ids.push(entry.id);
    }
    if (session !== state.device || !session) throw new Error(ui("设备已退出"));
    if (ids.length) sendingStatus(tid, ui("正在发送…"));
    return ids;
  }

  function unresolvedCreation() {
    return state.snapshot?.target && state.outbox.get(state.currentThreadId)?.find(job =>
      job.target && job.phase === "unknown" && state.unconfirmed.has(job.messageId));
  }

  function renderComposer() {
    const snap = state.snapshot;
    const input = $("composer-input");
    const checkingDraft = snap?.target && state.unconfirmed.has(state.draftClientMsgId);
    const check = checkingDraft || unresolvedCreation();
    $("upload-status").textContent = (snap?.target && state.pending.get(state.currentThreadId)?.label) ||
      (check ? ui("未收到回执，请核对状态或返回列表查看，避免重复发送。") : "");
    $("resume-draft").classList.toggle("hidden", !check || state.submitting);
    const disabled = !ready(snap);
    input.readOnly = !!checkingDraft;
    $("attach").disabled = input.readOnly;
    const selected = pendingModels.get(state.currentThreadId) || snap?.settings;
    const model = selected?.model || snap?.thread?.model;
    const effort = selected?.effort || snap?.thread?.reasoningEffort;
    const label = model?.replace(/^gpt-/i, "GPT-") || ui("模型");
    $("model-label").textContent = [label, ui(effortNames[effort]) || effort,
      ["priority", "fast"].includes(selected?.serviceTier) ? "⚡" :
      selected?.serviceTier === "ultrafast" ? ui("极速") : ""].filter(Boolean).join(" · ");
    $("model-picker").disabled = disabled || state.submitting || !!check;
    const send = $("send");
    const hasText = !!input.value.trim() || !!state.files.length;
    const active = !!activeSharedTurn(snap);
    const stop = active && snap.capabilities?.canInterrupt !== false && !hasText;
    send.disabled = disabled || (!stop && !hasText) || (state.submitting && stop);
    send.dataset.mode = stop ? "stop" : snap?.mode === "live" && !active ? "start" : "queue";
    if (check) {
      send.disabled = disabled || state.submitting;
      send.dataset.mode = "check";
      send.setAttribute("aria-label", ui("核对发送状态"));
      send.textContent = ui("核对");
      return;
    }
    send.setAttribute("aria-label", stop ? ui("停止当前轮") : ui("发送"));
    send.innerHTML = stop ? '<span class="stop-square"></span>' : icon("M12 20V4m-7 7 7-7 7 7", 22);
  }

  async function openModelPicker() {
    const snap = state.snapshot;
    if (!ready(snap)) return;
    const tid = snap.thread.id;
    $("sheet-menu-title").textContent = ui("模型设置");
    const area = $("menu-actions-list");
    area.innerHTML = `<p class="muted">${ui("正在读取可用模型…")}</p>`;
    const pending = area.firstChild;
    openSheet("sheet-menu");
    try {
      const { models } = await readWithTimeout(snap.target ? "/api/models" : "/api/threads/" + encodeURIComponent(tid) + "/models");
      if (!pending.isConnected || tid !== state.currentThreadId) return;
      if (!models?.length) {
        pending.textContent = ui("Mac 暂未提供可选模型。");
        return;
      }
      const settings = pendingModels.get(tid) || state.snapshot.settings || {};
      const current = settings.model || snap.thread.model;
      area.innerHTML = `<div class="model-form">
        <label>${ui("模型")}<select id="model-choice"></select></label>
        <label>${ui("推理强度")}<select id="effort-choice"></select></label>
        <label>${ui("速度")}<select id="tier-choice"></select></label>
        <p>${ui("从下次回复开始应用于此会话。加速可能消耗更多用量。")}</p>
        <button type="button" class="btn btn-primary" id="save-model">${ui("应用")}</button>
      </div>`;
      const select = $("model-choice"), effort = $("effort-choice"), speed = $("tier-choice");
      const save = $("save-model");
      for (const m of models) select.add(new Option(m.name, m.id));
      select.value = models.find(m => m.id === current)?.id || models.find(m => m.default)?.id || models[0].id;
      function refreshOptions() {
        const m = models[select.selectedIndex];
        const same = current === m.id;
        effort.replaceChildren();
        for (const e of m.efforts) effort.add(new Option(ui(effortNames[e]) || e, e));
        effort.disabled = !m.efforts.length;
        if (effort.disabled) effort.add(new Option(ui("自动"), ""));
        const chosen = same && (settings.effort || snap.thread.reasoningEffort);
        effort.value = m.efforts.includes(chosen) ? chosen : m.defaultEffort;
        if (effort.selectedIndex < 0) effort.selectedIndex = 0;
        speed.replaceChildren(new Option(ui("标准"), ""));
        for (const tier of m.tiers) {
          if (tier.id === "default") continue;
          const name = { priority: ui("快速"), fast: ui("快速"), ultrafast: ui("极速") }[tier.id] || tier.name;
          speed.add(new Option(name, tier.id));
        }
        speed.disabled = speed.options.length < 2;
        if (same && settings.serviceTier !== "default" && m.tiers.some(t => t.id === settings.serviceTier)) speed.value = settings.serviceTier;
      }
      refreshOptions();
      select.onchange = refreshOptions;
      save.onclick = async () => {
        if (tid !== state.currentThreadId) return;
        save.disabled = true;
        try {
          const options = { model: select.value, effort: effort.value || null, serviceTier: speed.value || null };
          if (state.snapshot?.mode === "history") {
            pendingModels.set(tid, options);
            renderComposer();
            closeSheets();
            return;
          }
          const updated = snap.target ? options : await api("/api/threads/" + encodeURIComponent(tid) + "/model", {
            method: "POST", json: options,
          });
          if (tid !== state.currentThreadId || !state.snapshot) return;
          pendingModels.delete(tid);
          state.snapshot.settings = updated;
          renderComposer();
          if (save.isConnected) closeSheets();
          showToast(ui("模型设置已更新"));
        } catch (err) {
          if (err.status !== 401) showToast(err.message || ui("设置失败"));
        } finally { save.disabled = false; }
      };
    } catch (err) {
      if (pending.isConnected) pending.textContent = ui("无法读取模型，请检查 Mac 端版本和连接后重试。");
    }
  }

  async function submitComposer() {
    if ($("send").disabled) return;
    const action = $("send").dataset.mode;
    // A delayed creation receipt belongs to the first message, even if
    // a new draft is already in the input. Never POST that draft on check.
    const unresolved = unresolvedCreation();
    if (unresolved) {
      unresolved.phase = "waiting";
      firstMessage(unresolved);
      renderOutbox();
      return deliverNext(state.currentThreadId);
    }
    if (action !== "stop") return sendMessage(action);
    const tid = state.currentThreadId;
    const expectedTurnId = state.snapshot?.activeTurnId;
    if (!expectedTurnId || !$("send").isConnected) return;
    $("send").disabled = true;
    try {
      await api(`/api/threads/${encodeURIComponent(tid)}/interrupt`, {
        method: "POST", json: { expectedTurnId },
      });
    } catch (error) {
      showToast(error.message);
    } finally {
      renderComposer();
    }
  }

  function autoResizeTextarea() {
    const ta = $("composer-input");
    ta.style.height = "auto";
    ta.style.height = Math.min(ta.scrollHeight, 120) + "px";
    paintComposerBots(state.botSpans);
  }

  function getDraftClientId() {
    if (!state.draftClientMsgId) {
      state.draftClientMsgId = genId();
    }
    return state.draftClientMsgId;
  }

  // A POST can reach the Mac while the response stalls. Race it against a
  // device-scoped receipt lookup. Only the first explicit send can write.
  async function createWithReceipt(tid, body, checkOnly) {
    const key = body.clientUserMessageId;
    const controller = new AbortController();
    const signal = controller.signal;
    const url = "/api/creations?messageId=" + encodeURIComponent(key);
    const device = state.device;
    let timer, deadline, postSettled = false, unsupported = false;
    const unknown = new Error(ui("暂时无法确认发送结果，已保留草稿"));
    async function lookup() {
      while (!signal.aborted && state.device === device) {
        sendingStatus(tid, ui("正在向 Mac 核对发送状态…"));
        try {
          const receipt = await api(url, { signal });
          if (["accepted", "unconfirmed"].includes(receipt?.status) && receipt.threadId) return receipt;
          if (postSettled && receipt?.status === "unknown") break;
          if (receipt?.status === "pending") sendingStatus(tid, ui("Mac 正在创建会话…"));
        } catch (error) {
          if (error.status === 401 || error.status === 403) throw error;
          if (error.status === 404) {
            unsupported = true;
            unknown.message = ui("Mac 端不支持核对，请先查看会话列表并更新 Righty");
            if (postSettled || checkOnly) break;
            return limit;
          }
        }
        if (checkOnly || signal.aborted) break;
        await new Promise(resolve => { timer = setTimeout(resolve, 2500); });
      }
      throw unknown;
    }
    const limit = new Promise((_, reject) => {
      deadline = setTimeout(() => reject(unknown), checkOnly ? 8000 : 25000);
    });
    try {
      let startCheck;
      const check = new Promise(resolve => { startCheck = resolve; }).then(lookup);
      const attempts = [limit, check];
      if (checkOnly) startCheck();
      else {
        timer = setTimeout(startCheck, 3000);
        attempts.push(api("/api/threads", { method: "POST", json: body, signal })
          .catch(error => {
            if (error.data?.committed === false || (error.status && error.status < 500)) throw error;
          }).then(result => {
            if (result?.threadId) return result;
            postSettled = true;
            if (unsupported) throw unknown;
            startCheck();
            return check;
          }));
      }
      const result = await Promise.race(attempts);
      state.unconfirmed.delete(key);
      return result;
    } catch (error) {
      if (error === unknown && state.device === device) state.unconfirmed.add(key);
      throw error;
    } finally {
      clearTimeout(deadline);
      clearTimeout(timer);
      controller.abort();
    }
  }

  // Each send owns its text, uploads and client ID from the moment of the tap.
  // Only the next unsent draft belongs to the composer.
  function useDraft(job = {}) {
    state.files = job.files || [];
    state.botSpans = cloneBotSpans(job.botSpans);
    state.composerText = job.text || "";
    state.draftClientMsgId = job.messageId || null;
    $("composer-input").value = job.text || "";
    renderFiles();
    autoResizeTextarea();
    renderComposer();
  }

  function hasDraft() {
    return !!($("composer-input").value || state.files.length);
  }

  function discardJob(tid, job) {
    const messages = state.outbox.get(tid);
    if (!messages) return;
    const i = messages.indexOf(job);
    if (i !== -1) messages.splice(i, 1);
    if (!messages.length) state.outbox.delete(tid);
  }

  function hasEcho(job, snap) {
    if (!snap || job.phase === "waiting" || job.phase === "saved" || snap.target) return false;
    if (snap.queue?.some(q => q.clientUserMessageId === job.messageId ||
        (job.queueId && q.id === job.queueId))) return true;
    // A different device can send the same text while this phone is uploading.
    // A legacy item without a client ID must belong to our confirmed turn.
    return snap.turns.some(turn => turn.items.some(item =>
      item.type === "userMessage" && (item.clientId === job.messageId ||
        (!item.clientId && job.turnId && turn.id === job.turnId))));
  }

  function renderOutbox() {
    const tid = state.currentThreadId;
    const snap = state.snapshot;
    const box = $("outbox");
    const messages = state.outbox.get(tid);
    if (!messages) {
      if (box.childElementCount) box.replaceChildren();
      return;
    }
    const visible = [];
    for (const job of [...messages]) {
      if (job.target && job.phase === "sending") continue; // First-message preview.
      if (hasEcho(job, snap)) {
        job.echoed = true;
        discardJob(tid, job);
        releaseFiles(job.files);
        continue;
      }
      visible.push(job);
    }
    const signature = JSON.stringify(visible.map(j => [j.messageId, j.phase, j.label]));
    if (box.dataset.signature === signature && box.childElementCount === visible.length) return;
    box.dataset.signature = signature;
    box.replaceChildren();
    for (const job of visible) {
      const row = document.createElement("div");
      row.className = "msg-row user";
      const bubble = document.createElement("div");
      bubble.className = "msg-bubble";
      paintBots(bubble, job.preview, job.botSpans);
      const label = document.createElement("div");
      label.className = "delivery-state";
      if (["failed", "unknown", "paused", "saved"].includes(job.phase)) {
        label.classList.add("failed");
        label.textContent = job.phase === "saved" ? ui("另存的草稿") :
          job.phase === "paused" ? ui("已暂停，请核对前一条") :
          job.phase === "failed" ? ui("发送失败") : ui("发送未确认");
        const recover = document.createElement("button");
        recover.type = "button";
        recover.textContent = ui("恢复草稿");
        recover.onclick = () => {
          if (tid !== state.currentThreadId) return;
          if (hasDraft()) return showToast(ui("请先处理输入框中的草稿"));
          discardJob(tid, job);
          useDraft(job);
          renderOutbox();
          $("composer-input").focus();
        };
        label.append(recover);
      } else label.textContent = job.label;
      row.append(bubble, label);
      box.append(row);
    }
  }

  function draftPreview({text, files}) {
    return [text, ...files.map(f => "📎 " + f.file.name)]
      .filter(Boolean).join("\n");
  }

  function sendMessage(mode) {
    const tid = state.currentThreadId;
    const snap = state.snapshot;
    const raw = $("composer-input").value;
    const text = raw.trim();
    if (!tid || !ready(snap) || (!text && !state.files.length)) return;
    const creating = snap.target && !state.submitting;
    const messageId = getDraftClientId();
    const offset = raw.length - raw.trimStart().length;
    const botSpans = state.botSpans
      .map((m) => ({ ...m, start: m.start - offset }))
      .filter((m) => m.start >= 0 && text.startsWith(m.token, m.start));
    const files = state.files;
    const preview = draftPreview({text, files});
    const job = {
      messageId, text, files, botSpans, preview, mode, target: creating ? snap.target : null, settings: snap.settings,
      history: snap.mode === "history" && snap.capabilities?.canContinue, chosen: pendingModels.get(tid),
      phase: "waiting", label: ui("等待发送"),
    };
    if (!state.outbox.has(tid)) state.outbox.set(tid, []);
    state.outbox.get(tid).push(job);
    drafts.delete(tid);
    useDraft();
    if (creating) firstMessage(job);
    renderOutbox();
    requestAnimationFrame(() => { if (tid === state.currentThreadId) scrollToBottom(); });
    void deliverNext(tid);
  }

  async function deliverNext(tid) {
    if (state.pending.has(tid)) return;
    const job = state.outbox.get(tid)?.find(j => j.phase === "waiting");
    if (!job) return;
    const { messageId: clientUserMessageId, text, files, botSpans = [], target, settings } = job;
    const payload = botInput(text, botSpans);
    const checking = target && state.unconfirmed.has(clientUserMessageId);
    const device = state.device;
    const current = () => state.pending.get(tid) === job && device === state.device;
    const active = () => tid === state.currentThreadId && current();
    job.phase = "sending";
    state.pending.set(tid, job);
    sendingStatus(tid, checking ? ui("正在核对…") : target ? ui("正在创建会话…") : ui("正在发送…"));
    if (active()) renderComposer();
    let posted = false;
    try {
      const attachmentIds = checking ? [] : await uploadFiles(files, tid);
      if (!current()) return;
      posted = true;
      if (target) {
        const result = await createWithReceipt(tid, {
          targetId: target.id, ...payload, clientUserMessageId, attachmentIds, settings,
        }, checking);
        if (!current()) return;
        const threadId = result.threadId;
        discardJob(tid, job);
        if (active()) saveDraft();
        const nextDraft = drafts.get(tid);
        drafts.delete(tid);
        // Follow-ups typed while the Mac allocated an ID belong to the same
        // conversation. An ambiguous first write must not start a second turn.
        const remaining = state.outbox.get(tid) || [];
        state.outbox.delete(tid);
        for (const next of remaining) next.target = null;
        // The real thread can already be open on the phone before its
        // creation receipt arrives. Preserve both independently typed drafts.
        if (nextDraft && (nextDraft.text || nextDraft.files.length)) {
          const viewing = state.currentThreadId === threadId;
          if (viewing ? hasDraft() : drafts.has(threadId)) {
            remaining.push({...nextDraft, messageId: nextDraft.messageId || genId(),
              preview: draftPreview(nextDraft), phase: "saved"});
          } else if (viewing) useDraft(nextDraft);
          else drafts.set(threadId, nextDraft);
        }
        if (result.status === "unconfirmed") {
          for (const next of remaining) if (next.phase === "waiting") next.phase = "paused";
          job.first = true;
          job.target = null;
          job.phase = "unknown";
          remaining.unshift(job);
        } else releaseFiles(files);
        if (remaining.length) state.outbox.set(threadId, [...(state.outbox.get(threadId) || []), ...remaining]);
        if (!active()) {
          if (state.currentThreadId === threadId) renderOutbox();
          void deliverNext(threadId);
          if (!state.currentThreadId && state.device) refreshThreads();
          return;
        }
        state.threads.unshift({ id: threadId, title: text.slice(0, 64), mode: "live", updatedAt: Date.now(),
          project: { id: target.group, name: target.name, order: target.order } });
        try { history.replaceState({ threadId }, ""); } catch (_) { /* Keep the confirmed thread. */ }
        openThread(threadId, null, job.first ? null : job, true);
        void deliverNext(threadId);
        return;
      }
      const chosen = job.chosen === pendingModels.get(tid) ? job.chosen : null;
      const post = path => api("/api/threads/" + encodeURIComponent(tid) + path, {
        method: "POST", json: { ...payload, clientUserMessageId, attachmentIds,
          settings: path === "/continue" ? chosen : undefined },
      });
      let res;
      let resumed = false;
      let ownershipChanged = false;
      // An upload can outlast the turn. Do not leave the follow-up in an
      // idle queue, or jump ahead of another message already waiting there.
      const latest = active() && state.snapshot;
      const nowIdle = ready(latest) && latest.mode === "live" && !latest.target &&
        !latest.activeTurnId && !latest.queue?.length;
      if (job.history || chosen) {
        res = await post("/continue");
        if (current() && chosen && chosen === pendingModels.get(tid)) pendingModels.delete(tid);
        resumed = res.disposition !== "desktop";
      } else if (job.mode === "start" || nowIdle) {
        try {
          res = await post("/turns");
        } catch (err) {
          // Only preflight conflicts guarantee turn/start was never sent.
          if (!current() || err.status !== 409 || !["turn_active", "thread_not_live"].includes(err.data?.error)) throw err;
          if (err.data.error === "thread_not_live") {
            res = await post("/continue");
            ownershipChanged = true;
          } else res = await post("/queue");
        }
      } else res = await post("/queue");
      if (!current()) return;
      releaseFiles(files);
      job.files = [];
      job.turnId = res.turn?.id;
      job.phase = "accepted";
      job.label = ui("已发送，正在同步…");
      job.queueId = res.queuedSubmission?.id;
      if (Array.isArray(res.queue) && active() && state.snapshot && !job.echoed) {
        // The server may already have consumed the new entry. Keep our
        // preview until a matching queue item or user message arrives.
        state.snapshot.queue = res.queue;
        renderQueue();
      }
      if (!active()) {
        discardJob(tid, job);
        return;
      }
      if (ownershipChanged) connectThreadStream(tid);
      else if (resumed) ensureLiveStream(tid);
      if (!job.echoed) {
        // Recheck a missed SSE echo without resending the POST.
        setTimeout(() => {
          if (state.currentThreadId === tid && state.outbox.get(tid)?.includes(job)) refreshCurrentSnapshot();
        }, 3500);
      }
    } catch (err) {
      if (!current() || job.echoed) return;
      if (err.data?.error === "invalid_attachment") files.forEach(file => { delete file.id; });
      job.phase = posted && err.data?.committed !== false && (!err.status || err.status >= 500) ? "unknown" : "failed";
      // A follow-up may depend on instructions or files in this message.
      // Preserve it for explicit recovery instead of executing it out of order.
      for (const next of state.outbox.get(tid) || []) {
        if (next.phase === "waiting") next.phase = "paused";
      }
      if (target) {
        if (active()) firstMessage();
        if (active() && !hasDraft()) {
          discardJob(tid, job);
          useDraft(job);
        } else if (!active() && !drafts.get(tid)?.text && !drafts.get(tid)?.files?.length) {
          discardJob(tid, job);
          drafts.set(tid, job);
        }
      }
      if (active()) showToast(err.message || ui("发送失败"), 3500);
      else showToast(ui("另一条会话未确认发送，已保留草稿"));
    } finally {
      if (current()) {
        state.pending.delete(tid);
        if (tid === state.currentThreadId) {
          renderOutbox();
          renderComposer();
        }
        void deliverNext(tid);
      }
    }
  }

  async function changeQueue(tid, item, action, params) {
    if (tid !== state.currentThreadId || queueActions.has(tid) || !ready(state.snapshot)) return false;
    const path = "/api/threads/" + encodeURIComponent(tid) + "/queue/" + encodeURIComponent(item.id);
    const msg = { edit: ui("已保存修改"), steer: ui("已插入当前回复"), withdraw: ui("已撤回排队消息") };
    const device = state.device;
    queueActions.add(tid);
    renderQueue();
    try {
      const oldQueue = state.snapshot.queue;
      const res = action === "withdraw" ? await api(path, { method: "DELETE" }) :
        await api(path + "/" + action, { method: "POST", json: { revision: item.revision, ...params } });
      if (tid !== state.currentThreadId) return true;
      if (state.snapshot?.queue === oldQueue && Array.isArray(res.queue)) state.snapshot.queue = res.queue;
      showToast(msg[action]);
      return true;
    } catch (err) {
      if (device !== state.device || err.status === 401) return false;
      if (tid === state.currentThreadId && err.status !== 400) await refreshCurrentSnapshot();
      if (device !== state.device) return false;
      const uncertain = action === "steer" && (!err.status || err.status >= 500);
      if (tid !== state.currentThreadId) {
        // The queue may have been claimed before the connection failed.
        // Keep the text with its own chat, never in the new chat's composer.
        if (uncertain) {
          const text = questionReplies(item.text)?.map(r => r.answer).join("\n") || userText(item);
          if (!state.outbox.has(tid)) state.outbox.set(tid, []);
          state.outbox.get(tid).push({
            messageId: item.clientUserMessageId || genId(), queueId: item.id,
            text, preview: text || ui("图片消息"), files: [], phase: "unknown",
          });
          showToast(ui("另一条会话的插话未确认，请返回核对。"));
        }
        return false;
      }
      if (uncertain) {
        // A network error after claiming a queue item has an unknown outcome.
        // Keep a copy without silently submitting it a second time.
        $("sheet-menu-title").textContent = ui("请先核对会话");
        const area = $("menu-actions-list");
        area.innerHTML = `<p class="sheet-tip">${ui("插话结果未确认，原消息暂存在这里。请核对后再决定是否重发。")}</p>` +
          `<textarea id="queue-edit" rows="4" aria-label="${ui("原消息")}" readonly></textarea>`;
        $("queue-edit").value = questionReplies(item.text)?.map(r => r.answer).join("\n") || userText(item);
        openSheet("sheet-menu");
      } else showToast(err.message || ui("消息操作失败"), 3500);
      return false;
    } finally {
      queueActions.delete(tid);
      if (tid === state.currentThreadId && state.snapshot) renderQueue();
    }
  }

  async function respondApproval(reqId, optId, epoch) {
    const tid = state.currentThreadId;
    if (!tid) return;
    for (const btn of document.querySelectorAll(`.approval-opt-btn[data-req-id="${CSS.escape(reqId)}"]`)) {
      btn.disabled = true;
    }
    try {
      await api(
        `/api/threads/${encodeURIComponent(tid)}/approvals/${encodeURIComponent(reqId)}/respond`,
        {
          method: "POST",
          json: { optionId: optId, connectionEpoch: epoch },
        }
      );
      if (tid === state.currentThreadId && state.snapshot) {
        state.snapshot.approvals = (state.snapshot.approvals || []).filter(
          (a) => a.requestId !== reqId
        );
        renderApprovals();
      }
      showToast(ui("已提交审批结果"));
    } catch (err) {
      if (err.status !== 401) {
        showToast(err.message || ui("审批提交失败"), 3500);
      }
      if (tid === state.currentThreadId) await refreshCurrentSnapshot();
    }
  }

  async function refreshCurrentSnapshot() {
    if (!state.currentThreadId) return;
    try {
      const previous = state.snapshot;
      const snap = await readWithTimeout(snapshotPath(state.currentThreadId));
      if (previous === state.snapshot && state.sseState === ui("已连接")) applySnapshot(snap);
    } catch (err) {
      if (err.status !== 401) showToast(err.message || ui("刷新失败"));
    }
  }

  function paintBots(container, text, spans = []) {
    if (!spans?.length) {
      container.textContent = text;
      return;
    }
    const fragment = document.createDocumentFragment();
    let cursor = 0;
    for (const {start, token} of spans) {
      if (start < cursor || !text.startsWith(token, start)) continue;
      const bot = document.createElement("span");
      bot.className = "bot-token";
      bot.textContent = token;
      fragment.append(text.slice(cursor, start), bot);
      cursor = start + token.length;
    }
    fragment.append(text.slice(cursor));
    container.replaceChildren(fragment);
  }

  // Only paint backgrounds behind the native textarea. The IME, caret,
  // selection and clipboard all work with the original plain text.
  function botEditor(input) {
    const wrapper = document.createElement("div");
    wrapper.className = "bot-editor";
    const layer = document.createElement("div");
    layer.className = "bot-layer";
    layer.setAttribute("aria-hidden", "true");
    input.before(wrapper);
    wrapper.append(layer, input);
    function syncScroll() {
      layer.scrollTop = input.scrollTop;
      layer.scrollLeft = input.scrollLeft;
    }
    input.addEventListener("scroll", syncScroll);
    return spans => {
      if (!spans.length) {
        layer.replaceChildren();
        return;
      }
      const text = input.value;
      paintBots(layer, text.endsWith("\n") ? text + "\n" : text, spans);
      syncScroll();
    };
  }

  // Store only explicit picks. Textarea selections and slice both use UTF-16 offsets.
  function cloneBotSpans(spans) {
    if (!Array.isArray(spans)) return [];
    return spans
      .filter((m) => m && typeof m.id === "string" && m.id && typeof m.token === "string" && m.token && Number.isInteger(m.start) && m.start >= 0)
      .map((m) => ({ id: m.id, start: m.start, token: m.token }))
      .sort((a, b) => a.start - b.start);
  }

  function botSpansEqual(a, b) {
    if (a.length !== b.length) return false;
    return a.every((m, i) => m.id === b[i].id && m.start === b[i].start && m.token === b[i].token);
  }

  function syncBotSpans(prevText, nextText, spans, caret) {
    if (!spans.length) return [];
    if (prevText === nextText) return spans.filter((m) => nextText.startsWith(m.token, m.start));
    const delta = nextText.length - prevText.length;
    let p = 0;
    let oldEnd = prevText.length;
    const tail = typeof caret === "number" && caret >= 0 && caret <= nextText.length ? nextText.length - caret : -1;
    if (tail >= 0 && prevText.length >= tail && prevText.endsWith(nextText.slice(caret))) {
      oldEnd = prevText.length - tail;
      const maxP = Math.min(oldEnd, caret);
      while (p < maxP && prevText[p] === nextText[p]) p++;
    } else {
      const minLen = Math.min(prevText.length, nextText.length);
      while (p < minLen && prevText[p] === nextText[p]) p++;
      let newEnd = nextText.length;
      while (oldEnd > p && newEnd > p && prevText[oldEnd - 1] === nextText[newEnd - 1]) {
        oldEnd--;
        newEnd--;
      }
    }
    return spans
      .flatMap((m) => {
        if (m.start >= oldEnd) return [{ ...m, start: m.start + delta }];
        if (m.start + m.token.length <= p) return [m];
        return []; // Editing the name turns it back into ordinary text.
      })
      .filter((m) => m.start >= 0 && nextText.startsWith(m.token, m.start));
  }

  function insertBotMention(input, spans, bot, at) {
    const token = "@" + (bot.displayName || bot.id);
    const next = input.value[at + 1] || "";
    const replacement = token + (/\s|[，。！？、；：,.:;!?]/.test(next) ? "" : " ");
    const shift = replacement.length - 1;
    const updated = spans
      .flatMap((m) => {
        if (m.start >= at + 1) return [{ ...m, start: m.start + shift }];
        if (m.start + m.token.length <= at) return [m];
        return [];
      });
    input.setRangeText(replacement, at, at + 1, "end");
    const caret = Math.min(input.value.length, at + replacement.length + (next === " " ? 1 : 0));
    updated.push({ id: bot.id, start: at, token });
    updated.sort((a, b) => a.start - b.start);
    return { spans: updated, text: input.value, caret };
  }

  function botInput(text, spans) {
    // Spans stay in document order, including repeated mentions of the same bot.
    const ids = new Set();
    let cursor = 0, linked = "";
    for (const { start, token, id } of spans) {
      if (start < cursor || !text.startsWith(token, start)) continue;
      ids.add(id);
      const safe = token.replace(/[\]\r\n]/g, "");
      linked += text.slice(cursor, start) + "[" + safe + "](plugin://" + id + "@righty)";
      cursor = start + token.length;
    }
    if (!ids.size) return { text };
    const botIds = [...ids];
    return { text: linked + text.slice(cursor), botIds, botId: botIds[0] };
  }

  function composerMentionTarget(at) {
    const input = $("composer-input");
    return {
      input,
      at,
      restoreMenu: false,
      getSpans: () => state.botSpans,
      setSpans: (next) => { state.botSpans = next; },
      onAfterInsert: (text) => {
        state.composerText = text;
        state.draftClientMsgId = null;
        renderComposer();
        autoResizeTextarea();
      },
    };
  }

  // Bots Drawer
  function openBotsSheet(targetOrAt) {
    const target = typeof targetOrAt === "number" ? composerMentionTarget(targetOrAt) : targetOrAt;
    if (!target) return;
    state.mentionTarget = target;
    const activeSpans = target.getSpans();
    const listEl = $("bots-list");
    if (!state.bots || state.bots.length === 0) {
      listEl.innerHTML = `<p class="muted">${ui("未发现已启用的 Righty Bot。")}</p>`;
    } else {
      listEl.innerHTML = state.bots
        .map((b) => {
          const selected = activeSpans.some((m) => m.id === b.id);
          const name = b.displayName || b.id;
          const cli = { agy: "Antigravity", grok: "Grok", codex: "Codex" }[b.provider] || b.provider;
          const ready = b.mcpReady === false ? ui("待加载") : "";
          const details = [cli, b.kind === "squad" ? ui("协作组") : "", ready].filter(Boolean);
          return `<button type="button" class="bot-item ${selected ? "selected" : ""}"
              aria-pressed="${selected}" data-bot-id="${escapeHtml(b.id)}">
              <span class="bot-avatar">${escapeHtml(name[0].toUpperCase())}</span>
              <strong>${escapeHtml(name)}</strong>
              <span class="bot-item-desc">${escapeHtml(details.join(" · "))}</span>
              ${selected ? icon("m4 12 5 5L20 6") : ""}
            </button>`;
        })
        .join("");
      for (const el of listEl.querySelectorAll(".bot-item")) {
        el.addEventListener("click", () => {
          const bid = el.getAttribute("data-bot-id");
          const bot = state.bots.find((b) => b.id === bid);
          const { input, at, restoreMenu } = target;
          if (!bot || !input.isConnected || !["@", "＠"].includes(input.value[at])) {
            return restoreMenu ? restoreMenuSheet(target) : closeSheets();
          }
          const result = insertBotMention(input, target.getSpans(), bot, at);
          target.setSpans(result.spans);
          target.onAfterInsert?.(result.text, result.caret);
          if (restoreMenu) restoreMenuSheet(target, result.caret);
          else {
            closeSheets();
            input.focus();
            input.setSelectionRange(result.caret, result.caret);
          }
        });
      }
    }
    openSheet("sheet-bots");
  }

  function dismissSheet() {
    const target = state.mentionTarget;
    if (target?.restoreMenu) return restoreMenuSheet(target);
    closeSheets();
    if (target?.input.isConnected) target.input.focus();
  }

  function restoreMenuSheet(target, caret = target.at + 1) {
    state.mentionTarget = null;
    $("sheet-bots").classList.add("hidden");
    $("sheet-menu").classList.remove("hidden");
    if (target.input?.isConnected) {
      target.input.focus();
      const pos = Math.min(target.input.value.length, Math.max(0, caret));
      target.input.setSelectionRange(pos, pos);
    }
  }

  // Menus
  let lastUpdate;
  function openPreferences() {
    $("sheet-menu-title").textContent = ui("语言与外观");
    const area = $("menu-actions-list");
    area.innerHTML = '<div class="prefs-form"><label>' + ui("语言") +
      '<select id="language"><option value="zh">简体中文</option><option value="en">English</option></select></label>' +
      '<label>' + ui("外观") + '<select id="theme"><option value="system">' + ui("跟随系统") +
      '</option><option value="light">' + ui("浅色") + '</option><option value="dark">' + ui("深色") +
      '</option></select></label><a id="prefs-save" class="btn btn-primary" href="#">' + ui("应用") + '</a></div>';
    const language = $("language"), theme = $("theme"), save = $("prefs-save");
    language.value = rightyLocale.language;
    theme.value = rightyLocale.theme;
    function sync() {
      if (android) save.href = "righty://preferences/" + language.value + "/" + theme.value;
      save.textContent = language.value === "en" ? "Apply" : "应用";
    }
    language.onchange = theme.onchange = sync;
    sync();
    save.onclick = event => {
      if (!android) event.preventDefault();
      rightyLocale.set(language.value, theme.value);
      closeSheets();
      if (state.device) {
        updateGlobalConnIndicator(state.codexConnected);
        renderThreadsList();
      }
      if (android) {
        $("loading-host").textContent = ui("更改服务器 · ") + location.hostname;
        if (lastUpdate) window.rightyUpdate(...lastUpdate);
      }
    };
    openSheet("sheet-menu");
  }

  function openListMenu() {
    $("sheet-menu-title").textContent = ui("设备与会话");
    $("menu-actions-list").innerHTML = `
      <div class="menu-device">
        ${ui("当前设备：")}${escapeHtml(state.device?.name || ui("手机浏览器"))}
      </div>
      <button type="button" class="menu-action-btn danger" id="menu-logout">${ui("退出并撤销此设备")}</button>
    `;
    if (android) {
      const serverLink = document.createElement("a");
      serverLink.className = "menu-action-btn server-edit";
      serverLink.href = "righty://server";
      serverLink.textContent = ui("服务器地址");
      const detail = document.createElement("small");
      detail.textContent = location.hostname;
      serverLink.appendChild(detail);
      const versionLink = document.createElement("a");
      versionLink.className = "menu-action-btn server-edit app-version";
      versionLink.href = "righty://check";
      versionLink.addEventListener("click", closeSheets);
      versionLink.textContent = document.querySelector(".pair-card .app-version").textContent;
      $("menu-logout").before(serverLink, versionLink);
    }
    const prefs = document.createElement("button");
    prefs.type = "button";
    prefs.className = "menu-action-btn";
    prefs.id = "menu-prefs";
    prefs.textContent = ui("语言与外观") + " · " + (rightyLocale.language === "en" ? "中文" : "English");
    prefs.onclick = openPreferences;
    $("menu-logout").before(prefs);
    $("menu-logout").addEventListener("click", doLogout);
    openSheet("sheet-menu");
  }

  const webPreview = createWebPreview({$, ui, icon, api, state, android, closeSheets});

  function openThreadMenu() {
    const snap = state.snapshot;
    const interruptId = snap?.capabilities?.canInterrupt !== false && activeSharedTurn(snap);
    $("sheet-menu-title").textContent = ui("会话操作");
    const items = [
      `<button type="button" class="menu-action-btn" id="menu-web">${ui("网页预览")}</button>`,
      `<button type="button" class="menu-action-btn" id="menu-refresh">${ui("刷新同步")}</button>`,
    ];
    const files = new Map();
    for (const turn of snap?.turns || []) {
      for (const item of turn.items) {
        for (const file of item.files || []) {
          files.delete(file.ref);
          files.set(file.ref, fileCard({...item, turnId:turn.id}, file));
        }
      }
    }
    if (files.size) items.unshift(`<button type="button" class="menu-action-btn" id="menu-files">${ui("会话文件")} · ${files.size}</button>`);
    if (interruptId) {
      items.push(
        `<button type="button" class="menu-action-btn danger" id="menu-interrupt">${ui("中断当前轮")}</button>`
      );
    }
    items.push(
      `<button type="button" class="menu-action-btn danger" id="menu-logout">${ui("退出并撤销此设备")}</button>`
    );
    $("menu-actions-list").innerHTML = items.join("");
    if (files.size) $("menu-files").onclick = () => {
      $("sheet-menu-title").textContent = ui("会话文件");
      const list = $("menu-actions-list");
      list.innerHTML = '<p class="sheet-tip">' + ui("仅列出已加载消息中的文件") + '</p>' +
        Array.from(files.values()).reverse().join("");
      for (const button of list.querySelectorAll("[data-file]")) button.onclick = () => openFile(button);
      list.scrollTop = 0;
    };
    $("menu-web").onclick = () => webPreview.open();
    $("menu-refresh").addEventListener("click", async () => {
      closeSheets();
      await refreshCurrentSnapshot();
    });
    if (interruptId) {
      $("menu-interrupt").addEventListener("click", async () => {
        closeSheets();
        if (snap !== state.snapshot || interruptId !== activeSharedTurn(snap)) return;
        try {
          await api(`/api/threads/${encodeURIComponent(state.currentThreadId)}/interrupt`, {
            method: "POST",
            json: { expectedTurnId: interruptId },
          });
          showToast(ui("已发送中断请求"));
        } catch (err) {
          if (err.status !== 401) showToast(err.message || ui("中断失败"));
        }
      });
    }
    $("menu-logout").addEventListener("click", doLogout);
    openSheet("sheet-menu");
  }

  async function doLogout() {
    closeSheets();
    try {
      await api("/api/auth/logout", { method: "POST" });
      handleAuthLost(ui("已退出并撤销当前设备。"));
    } catch (err) {
      if (err.status !== 401) showToast(ui("撤销未确认，请重试或在 Mac 上撤销此设备。"));
    }
  }

  // Wire up events
  function bindEvents() {
    $("timeline-items").addEventListener("click", openQuestion);
    $("approvals-dock").addEventListener("click", openQuestion);
    $("pair-form").addEventListener("submit", submitPair);
    $("thread-filter").addEventListener("input", renderThreadsList);
    $("shared-filter").onclick = event => {
      const button = event.currentTarget;
      button.setAttribute("aria-pressed", String(button.getAttribute("aria-pressed") !== "true"));
      renderThreadsList();
    };
    $("older-threads").addEventListener("click", () => refreshThreads(true));
    $("btn-new-thread").addEventListener("click", () => chooseProject(state.projects));
    $("project-groups").addEventListener("click", (event) => {
      const threadId = event.target.closest(".thread-card")?.dataset.threadId;
      if (!threadId) return;
      history.pushState({ threadId }, "");
      openThread(threadId);
    });
    $("retry-list").addEventListener("click", () => refreshThreads());
    $("pair-prefs").addEventListener("click", openPreferences);
    $("btn-list-menu").addEventListener("click", openListMenu);
    $("btn-back-threads").addEventListener("click", () => {
      if (history.state?.threadId || history.state?.targetId) history.back();
      else enterThreadsView();
    });
    window.addEventListener("popstate", (event) => {
      if (!state.device) return;
      if (webPreview.active()) {
        webPreview.close();
        if (event.state?.threadId === state.currentThreadId) return;
      }
      if (viewer) {
        closeFile();
        if (event.state?.threadId === state.currentThreadId) return;
      }
      restoreView(event.state);
    });
    $("timeline-scroll").addEventListener("scroll", () => {
      updateJump();
      checkHistory();
    }, { passive: true });
    $("jump-latest").addEventListener("click", scrollToBottom);
    let pickerThread;
    $("attach").addEventListener("click", () => {
      $("sheet-menu-title").textContent = ui("添加附件");
      const area = $("menu-actions-list");
      area.replaceChildren();
      for (const [id, label, path] of [
        ["camera-input", ui("拍照"), "M3 7h4l2-3h6l2 3h4v13H3z M16 13a4 4 0 1 1-8 0 4 4 0 1 1 8 0"],
        ["gallery-input", ui("相册"), "M3 4h18v16H3z M3 17l6-6 4 4 3-3 5 5 M16 8h.1"],
        ["file-input", ui("文件"), "M5 3h9l5 5v13H5z M14 3v6h5 M9 13h6 M9 17h4"],
      ]) {
        const btn = document.createElement("button");
        btn.type = "button";
        btn.className = "menu-action-btn attachment-choice";
        btn.innerHTML = icon(path, 22);
        btn.append(label);
        btn.onclick = () => {
          pickerThread = state.currentThreadId;
          closeSheets();
          $(id).click();
        };
        area.append(btn);
      }
      openSheet("sheet-menu");
    });
    for (const id of ["camera-input", "gallery-input", "file-input"]) {
      $(id).addEventListener("change", event => {
        if (!pickerThread || pickerThread === state.currentThreadId) selectFiles(event.target.files);
        event.target.value = "";
        pickerThread = null;
      });
      $(id).addEventListener("cancel", () => { pickerThread = null; });
    }
    $("composer-input").addEventListener("paste", event => {
      if (event.clipboardData?.files.length) {
        event.preventDefault();
        selectFiles(event.clipboardData.files);
      }
    });
    $("file-close").onclick = () => closeFile(true);
    $("file-mode").onclick = () => {
      if (!viewer?.data) return;
      const body = $("file-body");
      if (viewer.data.kind === "markdown") {
        viewer.positions ??= {};
        viewer.positions[viewer.switched] = body.scrollTop;
      }
      viewer.switched = !viewer.switched;
      showFileContent(viewer.data);
      if (viewer.positions?.[viewer.switched] != null) body.scrollTop = viewer.positions[viewer.switched];
    };
    $("file-prev").onclick = () => loadFilePage(viewer.page - 1);
    $("file-next").onclick = () => loadFilePage(viewer.page + 1);
    $("file-body").onclick = event => {
      const copy = event.target.closest(".code-head button.copy");
      if (copy) copyCode(copy);
      if (event.target.matches(".file-image img")) $("file-mode").click();
    };
    $("file-download").onclick = () => {
      if (viewer?.imageReady) downloadImage(viewer.data.blob, viewer.name);
    };
    $("image-download").onclick = event => {
      event.stopPropagation();
      if (fullImage?.ready) downloadImage(fullImage.blob, fullImage.name, fullImage.external);
    };
    $("image-viewer").addEventListener("click", closeImage);
    document.addEventListener("keydown", event => {
      if (event.key === "Escape" && !webPreview.back()) viewer ? closeFile(true) : closeImage();
    });
    $("timeline-items").addEventListener("error", event => {
      if (event.target.matches(".photo img")) {
        const photo = event.target.parentElement;
        const src = event.target.getAttribute("src");
        photo.dataset.retry = src;
        photo.textContent = src.startsWith("/api/threads/")
          ? ui("暂时无法读取原图，文件可能已失效或未授权。点此重试")
          : ui("图片加载失败，点此重试");
      }
    }, true);
    $("timeline-items").addEventListener("click", (event) => {
      const site = event.target.closest("[data-site]");
      if (site) return webPreview.open(site.dataset.site);
      const file = event.target.closest("[data-file]");
      if (file) return openFile(file);
      const photo = event.target.closest(".photo");
      if (photo?.dataset.retry) {
        photo.outerHTML = thumbnail(photo.dataset.retry, ui("会话图片"));
      } else if (photo) showImage(photo.querySelector("img").src);
      const button = event.target.closest(".code-head button.copy");
      if (button) copyCode(button);
    });
    $("retry-older").addEventListener("click", loadOlder);
    $("retry-thread").addEventListener("click", () => {
      $("retry-thread").classList.add("hidden");
      $("load-status").textContent = ui("正在重新连接…");
      connectThreadStream(state.currentThreadId);
    });
    $("send").addEventListener("click", submitComposer);
    $("composer-input").addEventListener("keydown", (event) => {
      if (!event.isComposing && event.key === "Enter" && (event.ctrlKey || event.metaKey)) {
        event.preventDefault();
        if ($("composer-input").value.trim() || state.files.length) $("send").click();
      }
    });
    const viewport = window.visualViewport;
    const resize = () => {
      if (!viewport || viewport.scale !== 1) return;
      const pinned = isNearBottom();
      $("app").style.height = viewport.height + "px";
      if (pinned) requestAnimationFrame(scrollToBottom);
      requestAnimationFrame(checkHistory);
    };
    viewport?.addEventListener("resize", resize);
    resize();
    $("btn-thread-menu").addEventListener("click", openThreadMenu);
    $("model-picker").addEventListener("click", openModelPicker);
    $("btn-close-bots").addEventListener("click", dismissSheet);
    $("btn-close-menu").addEventListener("click", closeSheets);
    $("sheet-backdrop").addEventListener("click", dismissSheet);
    $("resume-draft").addEventListener("click", () => {
      const unresolved = unresolvedCreation();
      if (state.submitting || !state.unconfirmed.delete(unresolved?.messageId || state.draftClientMsgId)) return;
      if (unresolved) {
        unresolved.phase = "failed";
        renderOutbox();
      }
      // Retain the idempotency key until the draft actually changes.
      renderComposer();
      $("composer-input").focus();
    });
    function checkBotTrigger({ data, target }) {
      const at = target.selectionStart - 1;
      if (!target.readOnly && (data === "@" || data === "＠") && target.value[at] === data &&
          $("sheet-bots").classList.contains("hidden")) openBotsSheet(at);
    }
    $("composer-input").addEventListener("compositionend", checkBotTrigger);
    $("composer-input").addEventListener("input", (event) => {
      const input = event.target;
      state.botSpans = syncBotSpans(state.composerText, input.value, state.botSpans, input.selectionStart);
      state.composerText = input.value;
      autoResizeTextarea();
      state.draftClientMsgId = null;
      renderComposer();
      if (!event.isComposing && event.inputType !== "insertFromPaste") checkBotTrigger(event);
    });

    function syncVisible() {
      if (document.visibilityState !== "visible") return;
      if (!state.device) {
        if ($("view-loading").classList.contains("active")) $("retry-session")?.click();
        return;
      }
      if (state.snapshot?.target) return;
      if (state.currentThreadId) connectThreadStream(state.currentThreadId);
      else refreshThreads();
    }
    document.addEventListener("visibilitychange", syncVisible);
    window.addEventListener("online", syncVisible);
    window.addEventListener("righty-network-changed", syncVisible);
  }

  function setupAndroid() {
    const offlineCheck = document.createElement("a");
    offlineCheck.className = "app-version hidden";
    offlineCheck.href = "righty://check";
    $("view-loading").appendChild(offlineCheck);
    window.rightyUpdate = (current, available, visible, checking, percent) => {
      lastUpdate = [current, available, visible, checking, percent];
      const busy = percent >= 0;
      for (const link of document.querySelectorAll(".app-version")) {
        link.textContent = "v" + current + " · " + (checking ? ui("正在检查…") : ui("检查更新"));
        link.classList.remove("hidden");
      }
      $("update-bar").classList.toggle("hidden", !visible);
      $("update-label").textContent = busy
        ? (percent === 100 ? ui("正在准备安装…") : ui("正在下载 v") + available + " · " + percent + "%")
        : ui("发现新版本 v") + available;
      $("update-now").classList.toggle("hidden", busy || checking);
      $("update-later").classList.toggle("hidden", busy);
    };
    const pair = $("view-pair");
    pair.classList.add("android");
    $("paired-host").textContent = location.hostname;
    $("loading-host").textContent = ui("更改服务器 · ") + location.hostname;
    $("loading-host").classList.remove("hidden");
    $("manual-pair").onclick = () => {
      pair.classList.add("manual");
      $("pair-code-input").focus();
    };
    window.rightyPair = code => {
      if (!pair.classList.contains("active") || state.device) return;
      pair.classList.add("manual");
      $("pair-code-input").value = code;
      $("pair-error").classList.add("hidden");
    };
    window.rightyBack = () => {
      if (webPreview.back()) return true;
      if (viewer) { closeFile(); return true; }
      if (!$("image-viewer").classList.contains("hidden")) closeImage();
      else if (!$("sheet-backdrop").classList.contains("hidden")) dismissSheet();
      else if (state.currentThreadId) $("btn-back-threads").click();
      else if (pair.classList.contains("active") && pair.classList.contains("manual")) {
        pair.classList.remove("manual");
        $("pair-code-input").value = "";
        $("pair-error").classList.add("hidden");
      } else return false;
      return true;
    };
  }

  async function checkSession() {
    try {
      const me = await readWithTimeout("/api/auth/me");
      state.device = me.device;
      state.csrfToken = me.csrfToken || "";
      await restoreView(history.state);
    } catch (err) {
      if (!android || err.status === 401) {
        showView("pair");
        if (android && $("pair-code-input").value) $("view-pair").classList.add("manual");
        return;
      }
      const loading = $("view-loading");
      loading.querySelector("p").textContent = ui("暂时无法连接 Mac，请检查网络和 Mac 在线状态。");
      if (!$("retry-session")) {
        const retry = document.createElement("button");
        retry.className = "btn btn-primary";
        retry.id = "retry-session";
        retry.textContent = ui("重新连接");
        retry.onclick = async () => {
          retry.disabled = true;
          try { await checkSession(); } finally { retry.disabled = false; }
        };
        loading.appendChild(retry);
      }
    }
  }

  const paintComposerBots = botEditor($("composer-input"));
  bindEvents();
  if (android) setupAndroid();
  consumeHashPairCode();
  checkSession();
})();
