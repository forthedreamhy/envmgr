(() => {
  'use strict';

  const DEFAULT_TOOL_CANDIDATES = [
    'node', 'python', 'go', 'rust', 'java', 'bun', 'deno',
    'pnpm', 'uv', 'ruby', 'zig', 'dotnet', 'terraform', 'kubectl', 'jq', 'gh'
  ];

  const TARGET_FILE_OPTIONS = [
    { value: 'auto', label: '自动 (mise.toml)', desc: '优先写入已有配置', tag: '推荐', tagTone: 'blue' },
    { value: 'mise.toml', label: 'mise.toml', desc: '项目配置', mono: true },
    { value: 'mise.local.toml', label: 'mise.local.toml', desc: '本地覆盖', mono: true, tag: '本地', tagTone: 'purple' },
    { value: '.tool-versions', label: '.tool-versions', desc: 'asdf 兼容', mono: true }
  ];

  const TAB_META = {
    overview: { title: '全局概览' },
    folder: { title: '文件夹版本' },
    installed: { title: '已安装版本' },
    available: { title: '可安装版本' },
    'uv-overview': { title: 'UV 全局概览' },
    'uv-installed': { title: 'UV 已安装版本' },
    'uv-available': { title: 'UV 可安装版本' },
    'uv-tools': { title: 'UV 全局工具' }
  };

  const UV_STARTER_TOOLS = [
    { name: 'ruff', desc: '极速 Linter 与格式化' },
    { name: 'httpie', desc: '命令行 HTTP 客户端' },
    { name: 'pytest', desc: 'Python 单元测试框架' },
    { name: 'mypy', desc: '静态类型检查器' },
    { name: 'pre-commit', desc: 'Git 提交钩子管理' },
    { name: 'ipython', desc: '交互式 Python 终端' },
    { name: 'black', desc: '代码格式化工具' },
    { name: 'yt-dlp', desc: '命令行音视频下载' }
  ];

  const state = {
    tab: 'overview',
    overview: null,
    uvOverview: null,
    uvPythons: [],
    uvPythonsLoaded: false,
    uvPythonsLoading: false,
    uvFolder: null,
    uvImplFilter: 'all',
    appState: { last_folder: '', recent_folders: [], favorite_tools: [] },
    appVersion: '',
    canPick: true,
    workingDir: '',
    configFile: '',
    currentFolder: null,
    outdatedMap: new Map(),
    selectedTool: 'node',
    remoteVersions: [],
    remoteLimit: 120,
    remoteLoading: false,
    remoteReqSeq: 0,
    registryItems: [],
    registryTotal: 0,
    registryReqSeq: 0,
    folderReqSeq: 0,
    tasks: [],
    tasksRevision: 0,
    runningTaskIds: new Set(),
    pollTimer: null,
    registryDebounce: null,
    folderTargetFile: 'auto',
    dropdown: {
      open: false,
      anchor: null,
      owner: null,
      items: [],
      activeIndex: -1,
      selectedValue: '',
      onSelect: null,
      footerAction: null,
      reopen: null
    }
  };

  const $ = (id) => document.getElementById(id);

  // ---------- Helpers ----------

  function esc(str) {
    return String(str ?? '')
      .replace(/&/g, '&amp;')
      .replace(/</g, '&lt;')
      .replace(/>/g, '&gt;')
      .replace(/"/g, '&quot;')
      .replace(/'/g, '&#39;');
  }

  function formatDate(iso) {
    if (!iso) return '—';
    const idx = iso.indexOf('T');
    return idx > 0 ? iso.slice(0, idx) : iso;
  }

  function baseName(p) {
    if (!p) return '';
    const parts = p.replace(/[\\/]+$/, '').split(/[\\/]/);
    return parts[parts.length - 1] || p;
  }

  function showToast(msg, type = 'info') {
    const stack = $('toast-stack');
    const el = document.createElement('div');
    el.className = `toast ${type}`;
    el.textContent = msg;
    stack.appendChild(el);
    setTimeout(() => {
      el.style.opacity = '0';
      el.style.transition = 'opacity 0.25s';
      setTimeout(() => el.remove(), 260);
    }, 3200);
  }

  async function api(path, options = {}) {
    const opts = { cache: 'no-store', ...options };
    const method = String(opts.method || 'GET').toUpperCase();
    const headers = { ...(opts.headers || {}) };
    if (method !== 'GET' && method !== 'HEAD') {
      headers['X-EnvMgr-Client'] = '1';
    }
    if (opts.body && typeof opts.body !== 'string') {
      opts.body = JSON.stringify(opts.body);
      headers['Content-Type'] = 'application/json';
    }
    if (Object.keys(headers).length > 0) {
      opts.headers = headers;
    }
    const res = await fetch(path, opts);
    const text = await res.text();
    let data = {};
    try {
      data = text ? JSON.parse(text) : {};
    } catch {
      data = { error: text };
    }
    if (!res.ok) {
      throw new Error(data.error || `请求失败 (${res.status})`);
    }
    return data;
  }

  function getInstalledVersionsMap() {
    const map = new Map();
    const list = state.overview?.installed_tools || [];
    for (const item of list) {
      if (!map.has(item.tool)) map.set(item.tool, []);
      map.get(item.tool).push(item.version);
    }
    return map;
  }

  function getFolderActiveSet() {
    const set = new Set();
    for (const t of (state.currentFolder?.tools || [])) {
      set.add(`${t.tool.toLowerCase()}@${t.version}`);
    }
    return set;
  }

  function buildVersionOptions(tool, currentVer, installedMap) {
    const installed = installedMap.get(tool) || [];
    const seen = new Set();
    const opts = [];

    const add = (val, label, tag, tagTone) => {
      if (!val || seen.has(val)) return;
      seen.add(val);
      opts.push({ val, label, tag, tagTone });
    };

    for (const v of installed) {
      if (v === currentVer) {
        add(v, v, '当前', 'blue');
      } else {
        add(v, v, '已安装', 'green');
      }
    }
    if (currentVer && !seen.has(currentVer)) {
      add(currentVer, currentVer, '当前', 'blue');
    }
    add('latest', 'latest', '最新稳定版', 'purple');
    if (tool === 'node') {
      add('lts', 'lts', '长期支持版', 'purple');
    }
    return opts;
  }

  function renderVersionCSelect(kind, tool, currentVer, requestedVer, installedMap) {
    const opts = buildVersionOptions(tool, currentVer, installedMap);
    const selected = opts.find((o) => o.val === currentVer || o.val === requestedVer) || opts[0];
    const displayText = selected ? `${selected.label}${selected.tag ? ` · ${selected.tag}` : ''}` : '选择版本';
    return `
      <div class="cselect js-version-cselect" data-kind="${esc(kind)}" data-tool="${esc(tool)}" data-current="${esc(currentVer || '')}" data-value="${esc(selected ? selected.val : '')}">
        <button type="button" class="cselect-trigger" aria-haspopup="listbox">
          <span class="cselect-label mono truncate">${esc(displayText)}</span>
          <span class="cselect-chevron"></span>
        </button>
      </div>`;
  }

  function getFavoriteTools() {
    return state.appState?.favorite_tools || [];
  }

  function isFavoriteTool(tool) {
    const low = (tool || '').toLowerCase();
    return getFavoriteTools().some((t) => t.toLowerCase() === low);
  }

  async function toggleFavoriteTool(tool) {
    const clean = (tool || '').trim();
    if (!clean) return;
    try {
      const res = await api('/api/tools/favorite', { method: 'POST', body: { tool: clean } });
      if (res.state) {
        state.appState = res.state;
        renderFavoriteChips();
        if (state.registryItems.length > 0) {
          renderRegistryList($('registry-search').value);
        }
        if (state.dropdown.open && state.dropdown.reopen) {
          state.dropdown.reopen();
        }
      }
    } catch (err) {
      showToast(`收藏操作失败：${err.message}`, 'error');
    }
  }

  // ---------- Unified Custom Dropdown Popover ----------

  function closeDropdown() {
    const pop = $('dropdown-popover');
    if (state.dropdown.owner) {
      state.dropdown.owner.classList.remove('open');
    }
    state.dropdown = {
      open: false,
      anchor: null,
      owner: null,
      items: [],
      activeIndex: -1,
      selectedValue: '',
      onSelect: null,
      footerAction: null,
      reopen: null
    };
    pop.classList.add('hidden');
    pop.classList.remove('open-up');
    pop.innerHTML = '';
  }

  function positionDropdown(anchorEl, minWidth = 0) {
    const pop = $('dropdown-popover');
    const rect = anchorEl.getBoundingClientRect();
    const vw = window.innerWidth;
    const vh = window.innerHeight;
    const width = Math.min(Math.max(rect.width, minWidth), vw - 24);

    pop.style.width = `${width}px`;
    let left = rect.left;
    if (left + width > vw - 12) {
      left = Math.max(12, vw - width - 12);
    }
    pop.style.left = `${left}px`;

    const spaceBelow = vh - rect.bottom - 12;
    const spaceAbove = rect.top - 12;
    const desiredHeight = Math.min(pop.scrollHeight || 260, 290);

    if (spaceBelow < Math.min(desiredHeight, 180) && spaceAbove > spaceBelow) {
      pop.classList.add('open-up');
      pop.style.top = 'auto';
      pop.style.bottom = `${vh - rect.top + 5}px`;
      pop.style.maxHeight = `${Math.min(290, spaceAbove)}px`;
    } else {
      pop.classList.remove('open-up');
      pop.style.bottom = 'auto';
      pop.style.top = `${rect.bottom + 5}px`;
      pop.style.maxHeight = `${Math.min(290, Math.max(140, spaceBelow))}px`;
    }
  }

  function openDropdown({ anchor, owner, items, selectedValue = '', showCheck = false, emptyText = '无匹配项', minWidth = 0, onSelect, footerAction = null, reopen = null }) {
    if (state.dropdown.owner && state.dropdown.owner !== owner) {
      state.dropdown.owner.classList.remove('open');
    }
    const pop = $('dropdown-popover');
    const selectable = [];
    let lastGroup = null;
    let html = '<div class="dropdown-scroll">';

    for (const item of items) {
      if (item.group && item.group !== lastGroup) {
        lastGroup = item.group;
        html += `<div class="dropdown-group-label">${esc(item.group)}</div>`;
      }
      const idx = selectable.length;
      selectable.push(item);
      const isSelected = selectedValue !== '' && item.value === selectedValue;
      const tagHtml = item.tag ? `<span class="dropdown-opt-tag ${esc(item.tagTone || 'muted')}">${esc(item.tag)}</span>` : '';
      const descHtml = item.desc ? `<span class="dropdown-opt-desc">${esc(item.desc)}</span>` : '';
      const checkHtml = showCheck ? `<span class="dropdown-opt-check">${isSelected ? '✓' : ''}</span>` : '';
      const favHtml = item.favoritable
        ? `<span class="fav-star-btn ${item.isFav ? 'is-fav' : ''} js-toggle-fav-tool" data-tool="${esc(item.value)}" title="${item.isFav ? '取消收藏' : '收藏并置顶'}">${item.isFav ? '★' : '☆'}</span>`
        : '';

      html += `
        <div class="dropdown-option ${isSelected ? 'selected' : ''}" data-dd-idx="${idx}" role="option" aria-selected="${isSelected}">
          <span class="dropdown-opt-main">
            ${checkHtml}
            <span class="dropdown-opt-text">
              <span class="dropdown-opt-label ${item.mono ? 'mono' : ''}">${esc(item.label)}</span>
              ${descHtml}
            </span>
          </span>
          <span class="dropdown-opt-side">${tagHtml}${favHtml}</span>
        </div>`;
    }

    if (selectable.length === 0) {
      html += `<div class="dropdown-empty">${esc(emptyText)}</div>`;
    }
    html += '</div>';

    if (footerAction) {
      html += `
        <div class="dropdown-footer">
          <button type="button" class="dropdown-footer-btn" id="dd-footer-action">
            <span>${esc(footerAction.label)}</span>
          </button>
        </div>`;
    }

    pop.innerHTML = html;
    pop.classList.remove('hidden');
    if (owner) owner.classList.add('open');

    const initialActive = selectable.findIndex((it) => selectedValue !== '' && it.value === selectedValue);
    state.dropdown = {
      open: true,
      anchor,
      owner,
      items: selectable,
      activeIndex: initialActive >= 0 ? initialActive : (selectable.length > 0 ? 0 : -1),
      selectedValue,
      onSelect,
      footerAction,
      reopen
    };

    positionDropdown(anchor, minWidth);
    syncDropdownActiveHighlight();
  }

  function syncDropdownActiveHighlight() {
    const pop = $('dropdown-popover');
    const nodes = pop.querySelectorAll('.dropdown-option');
    nodes.forEach((node, idx) => {
      const active = idx === state.dropdown.activeIndex;
      node.classList.toggle('active', active);
      if (active) {
        node.scrollIntoView({ block: 'nearest' });
      }
    });
  }

  function getToolSuggestions(query) {
    const q = (query || '').trim().toLowerCase();
    const installedTools = new Set((state.overview?.installed_tools || []).map((x) => x.tool.toLowerCase()));
    const globalTools = new Set((state.overview?.global_tools || []).map((x) => x.tool.toLowerCase()));
    const favorites = getFavoriteTools();
    const seen = new Set();
    const items = [];

    const badgeFor = (name) => {
      const low = name.toLowerCase();
      if (globalTools.has(low)) return { tag: '全局', tagTone: 'blue' };
      if (installedTools.has(low)) return { tag: '已安装', tagTone: 'green' };
      return { tag: '', tagTone: 'muted' };
    };

    const push = (name, group, isFav, desc = '') => {
      const key = name.toLowerCase();
      if (seen.has(key)) return;
      if (q && !key.includes(q) && !desc.toLowerCase().includes(q)) return;
      seen.add(key);
      const { tag, tagTone } = badgeFor(name);
      items.push({
        value: name,
        label: name,
        mono: true,
        group,
        tag,
        tagTone,
        desc,
        favoritable: true,
        isFav
      });
    };

    // 1. Favorite tools always come first!
    for (const name of favorites) {
      push(name, '已收藏', true);
    }

    // 2. Local installed / global tools
    const localNames = Array.from(new Set([
      ...(state.overview?.global_tools || []).map((x) => x.tool),
      ...(state.overview?.installed_tools || []).map((x) => x.tool)
    ])).sort();
    for (const name of localNames) {
      push(name, '本机已有', false);
    }

    // 3. Default candidates (no "常用" badge — user can star to pin to top)
    for (const name of DEFAULT_TOOL_CANDIDATES) {
      push(name, '更多工具', false);
    }

    // 4. Cached registry matches when searching
    if (q && state.registryItems.length > 0) {
      for (const reg of state.registryItems) {
        if (items.length >= 28) break;
        push(reg.short, 'mise Registry', false, reg.description || '');
      }
    }
    return items;
  }

  function getVersionSuggestions(tool, query) {
    const t = (tool || '').trim();
    const q = (query || '').trim().toLowerCase();
    const installed = getInstalledVersionsMap().get(t) || [];
    const globalSet = new Set((state.overview?.global_tools || []).filter((x) => x.tool === t).map((x) => x.version));
    const items = [];

    for (const v of installed) {
      if (q && !v.toLowerCase().includes(q)) continue;
      items.push({
        value: v,
        label: v,
        mono: true,
        group: t ? `${t} 已安装` : '本机已安装',
        tag: globalSet.has(v) ? '全局' : '已安装',
        tagTone: globalSet.has(v) ? 'blue' : 'green'
      });
    }

    const presets = [
      { value: 'latest', label: 'latest', desc: '最新稳定版本', tag: '推荐', tagTone: 'purple' }
    ];
    if (!t || t === 'node') {
      presets.push({ value: 'lts', label: 'lts', desc: '长期支持版本', tag: 'LTS', tagTone: 'purple' });
    }
    for (const p of presets) {
      if (q && !p.value.includes(q) && !p.desc.toLowerCase().includes(q)) continue;
      items.push({ ...p, mono: true, group: '快捷版本' });
    }
    return items;
  }

  function setComboValue(inputEl, value) {
    if (!inputEl) return;
    inputEl.value = value;
    syncComboHasValue(inputEl);
  }

  function syncComboHasValue(inputEl) {
    const wrap = inputEl?.closest('.combo-wrap');
    if (wrap) {
      wrap.classList.toggle('has-value', inputEl.value.length > 0);
    }
  }

  function openComboById(inputId) {
    const inputEl = $(inputId);
    if (!inputEl) return;
    if (inputId === 'folder-add-tool') {
      openToolCombo(inputEl);
    } else if (inputId === 'folder-add-version') {
      openVersionCombo(inputEl, 'folder-add-tool');
    } else if (
      inputId === 'folder-uv-version' ||
      inputId === 'uv-global-version' ||
      inputId === 'uv-tool-install-python'
    ) {
      openUVPythonCombo(inputEl);
    }
  }

  function getUVPythonSuggestions(query) {
    const q = (query || '').trim().toLowerCase();
    const installed = state.uvOverview?.installed_pythons || [];
    const globalPin = state.uvOverview?.info?.global_pin || '';
    const seen = new Set();
    const items = [];

    for (const py of installed) {
      const val = py.version;
      if (seen.has(val)) continue;
      if (q && !val.toLowerCase().includes(q) && !(py.key || '').toLowerCase().includes(q)) continue;
      seen.add(val);
      items.push({
        value: val,
        label: val,
        mono: true,
        group: 'uv 已安装 Python',
        tag: py.is_global_pin || val === globalPin ? '全局' : '已安装',
        tagTone: py.is_global_pin || val === globalPin ? 'blue' : 'green'
      });
    }

    const series = ['3.14', '3.13', '3.12', '3.11', '3.10'];
    for (const s of series) {
      if (seen.has(s)) continue;
      if (q && !s.includes(q)) continue;
      items.push({
        value: s,
        label: s,
        mono: true,
        group: '常用主版本系列',
        tag: '自动匹配',
        tagTone: 'purple'
      });
    }
    return items;
  }

  function openUVPythonCombo(inputEl) {
    const wrap = inputEl.closest('.combo-wrap');
    const items = getUVPythonSuggestions(inputEl.value);
    openDropdown({
      anchor: wrap || inputEl,
      owner: wrap,
      items,
      selectedValue: inputEl.value.trim(),
      emptyText: '可直接输入 Python 版本 (如 3.12 / 3.13.2)',
      minWidth: 0,
      reopen: () => openUVPythonCombo(inputEl),
      onSelect: (item) => {
        setComboValue(inputEl, item.value);
        closeDropdown();
      },
      footerAction: {
        label: '查看 uv 全部可安装 Python',
        run: () => {
          closeDropdown();
          switchTab('uv-available');
        }
      }
    });
  }

  function openToolCombo(inputEl) {
    const wrap = inputEl.closest('.combo-wrap');
    const items = getToolSuggestions(inputEl.value);
    openDropdown({
      anchor: wrap || inputEl,
      owner: wrap,
      items,
      selectedValue: inputEl.value.trim(),
      emptyText: '可直接输入任意工具名',
      minWidth: 0,
      reopen: () => openToolCombo(inputEl),
      onSelect: (item) => {
        setComboValue(inputEl, item.value);
        closeDropdown();
      },
      footerAction: {
        label: '浏览全部可安装工具',
        run: () => {
          const q = inputEl.value.trim();
          closeDropdown();
          switchTab('available');
          if (q) {
            $('registry-search').value = q;
            loadRegistry(q);
          }
        }
      }
    });
  }

  function openVersionCombo(inputEl, toolInputId) {
    const wrap = inputEl.closest('.combo-wrap');
    const tool = ($(toolInputId)?.value || '').trim();
    const items = getVersionSuggestions(tool, inputEl.value);
    openDropdown({
      anchor: wrap || inputEl,
      owner: wrap,
      items,
      selectedValue: inputEl.value.trim(),
      emptyText: '可直接输入版本号',
      minWidth: 0,
      reopen: () => openVersionCombo(inputEl, toolInputId),
      onSelect: (item) => {
        setComboValue(inputEl, item.value);
        closeDropdown();
      },
      footerAction: tool ? {
        label: `查看 ${tool} 全部远程版本`,
        run: () => {
          closeDropdown();
          switchTab('available');
          loadRemoteVersions(tool);
        }
      } : null
    });
  }

  function openTargetFileSelect(cselectEl) {
    openDropdown({
      anchor: cselectEl,
      owner: cselectEl,
      items: TARGET_FILE_OPTIONS,
      selectedValue: state.folderTargetFile,
      showCheck: true,
      minWidth: 0,
      onSelect: (item) => {
        state.folderTargetFile = item.value;
        cselectEl.dataset.value = item.value;
        cselectEl.querySelector('.cselect-label').textContent = item.label;
        closeDropdown();
      }
    });
  }

  function openRowVersionSelect(cselectEl) {
    const tool = cselectEl.dataset.tool || '';
    const currentVer = cselectEl.dataset.current || '';
    const selectedVal = cselectEl.dataset.value || '';
    const opts = buildVersionOptions(tool, currentVer, getInstalledVersionsMap());
    const items = opts.map((o) => ({
      value: o.val,
      label: o.label,
      mono: true,
      tag: o.tag,
      tagTone: o.tagTone
    }));
    openDropdown({
      anchor: cselectEl,
      owner: cselectEl,
      items,
      selectedValue: selectedVal,
      showCheck: true,
      minWidth: 0,
      onSelect: (item) => {
        cselectEl.dataset.value = item.value;
        const text = `${item.label}${item.tag ? ` · ${item.tag}` : ''}`;
        cselectEl.querySelector('.cselect-label').textContent = text;
        closeDropdown();
      },
      footerAction: {
        label: `查看 ${tool} 全部远程版本`,
        run: () => {
          closeDropdown();
          switchTab('available');
          loadRemoteVersions(tool);
        }
      }
    });
  }

  // ---------- Navigation & Theme ----------

  function switchTab(tab) {
    state.tab = tab;
    document.querySelectorAll('.nav-item').forEach((btn) => {
      btn.classList.toggle('active', btn.dataset.tab === tab);
    });
    document.querySelectorAll('.view').forEach((v) => {
      v.classList.toggle('active', v.id === `view-${tab}`);
    });
    const meta = TAB_META[tab] || TAB_META.overview;
    $('page-title').textContent = meta.title;

    if (tab === 'available') {
      if (state.registryItems.length === 0) {
        loadRegistry('');
      }
      if (state.remoteVersions.length === 0 && !state.remoteLoading) {
        loadRemoteVersions(state.selectedTool);
      }
      renderRemoteFolderHint();
    } else if (tab === 'uv-overview' || tab === 'uv-installed') {
      if (!state.uvOverview) {
        loadUVOverview();
      }
    } else if (tab === 'uv-available') {
      if (!state.uvOverview) {
        loadUVOverview();
      }
      if (!state.uvPythonsLoaded && !state.uvPythonsLoading) {
        loadUVPythons();
      }
    } else if (tab === 'uv-tools') {
      if (!state.uvOverview) {
        loadUVOverview();
      }
      renderUVTools();
    }
  }

  function initTheme() {
    const saved = localStorage.getItem('envmgr-theme') || localStorage.getItem('mise-gui-theme') || 'dark';
    document.body.classList.toggle('theme-light', saved === 'light');
  }

  function toggleTheme() {
    const isLight = document.body.classList.toggle('theme-light');
    localStorage.setItem('envmgr-theme', isLight ? 'light' : 'dark');
  }

  // ---------- Data Loaders ----------

  async function loadOverview() {
    try {
      const data = await api('/api/overview');
      state.overview = data;
      renderOverview();
      renderInstalled();
      // Re-render folder tools so installed dropdown options stay fresh.
      if (state.currentFolder) {
        renderFolderView();
      }
      if (data.mise_available) {
        loadOutdated(false);
      }
    } catch (err) {
      showToast(`加载概览失败：${err.message}`, 'error');
    }
  }

  async function loadOutdated(refresh = false) {
    try {
      const url = refresh ? '/api/outdated?refresh=1' : '/api/outdated';
      const res = await api(url);
      const next = new Map();
      for (const item of (res.items || [])) {
        if (item.tool && item.latest) {
          next.set(item.tool.toLowerCase(), item);
        }
      }
      state.outdatedMap = next;
      renderGlobalToolsTable();
    } catch {
      // Outdated check is optional and non-blocking; ignore offline/network errors.
    }
  }

  async function loadAppState() {
    try {
      const res = await api('/api/state');
      state.appState = res.state || { last_folder: '', recent_folders: [], favorite_tools: [] };
      state.appVersion = res.app_version || '';
      state.canPick = Boolean(res.can_pick);
      state.workingDir = res.working_dir || '';
      state.configFile = res.config_file || '';
      const brandVerEl = $('brand-version');
      if (brandVerEl) {
        brandVerEl.textContent = state.appVersion ? `v${state.appVersion}` : '';
      }
      renderRecentFolders();
      renderFavoriteChips();
      renderDoctorEnv();
      if (state.appState.last_folder) {
        await loadFolder(state.appState.last_folder, false);
      } else {
        renderFolderView();
      }
    } catch (err) {
      showToast(`读取本地状态失败：${err.message}`, 'error');
    }
  }

  async function loadFolder(dir, remember = true) {
    const clean = (dir || '').trim();
    if (!clean) return;
    const reqSeq = ++state.folderReqSeq;
    try {
      const qs = new URLSearchParams({ dir: clean, remember: remember ? '1' : '0' });
      const res = await api(`/api/folder?${qs.toString()}`);
      if (reqSeq !== state.folderReqSeq) return;
      state.currentFolder = res.folder;
      if (res.state) {
        state.appState = res.state;
        renderRecentFolders();
      }
      $('folder-path-input').value = res.folder.dir || clean;
      renderFolderView();
      renderOverviewKPIs();
      renderInstalled();
      renderRemoteFolderHint();
      if (res.folder.exists) {
        await loadUVFolder(res.folder.dir);
      } else {
        state.uvFolder = null;
        renderUVFolderCards();
        showToast(`目录不存在：${clean}`, 'error');
      }
    } catch (err) {
      if (reqSeq !== state.folderReqSeq) return;
      showToast(`加载文件夹失败：${err.message}`, 'error');
    }
  }

  async function pickFolderAndOpen() {
    try {
      const defaultDir = state.currentFolder?.dir || state.workingDir || '';
      const res = await api('/api/folders/pick', {
        method: 'POST',
        body: { default_dir: defaultDir }
      });
      if (res.cancelled) return;
      state.currentFolder = res.folder;
      if (res.state) {
        state.appState = res.state;
        renderRecentFolders();
      }
      $('folder-path-input').value = res.folder.dir || '';
      renderFolderView();
      renderOverviewKPIs();
      renderInstalled();
      renderRemoteFolderHint();
      if (res.folder.exists) {
        await loadUVFolder(res.folder.dir);
      }
      switchTab('folder');
      showToast(`已切换到目录：${baseName(res.folder.dir)}`, 'success');
    } catch (err) {
      showToast(err.message, 'error');
      switchTab('folder');
      $('folder-path-input').focus();
    }
  }

  // ---------- uv Data Loaders & Renderers ----------

  async function loadUVOverview(refresh = false) {
    try {
      const url = refresh ? '/api/uv/overview?refresh=1' : '/api/uv/overview';
      const data = await api(url);
      state.uvOverview = data;
      renderUVOverview();
      renderUVTools();
    } catch (err) {
      showToast(`加载 uv 状态失败：${err.message}`, 'error');
    }
  }

  async function loadUVPythons() {
    state.uvPythonsLoading = true;
    $('uv-available-container').innerHTML = `<div class="empty-hint">正在从 uv 获取可安装 Python 列表...</div>`;
    try {
      const qs = new URLSearchParams({
        all: $('uv-opt-all-versions').checked ? '1' : '0'
      });
      if (state.currentFolder?.exists) {
        qs.set('dir', state.currentFolder.dir);
      }
      const res = await api(`/api/uv/pythons?${qs.toString()}`);
      state.uvPythons = res.items || [];
      state.uvPythonsLoaded = true;
      renderUVAvailablePythons();
    } catch (err) {
      $('uv-available-container').innerHTML = `<div class="empty-hint">${esc(err.message)}</div>`;
    } finally {
      state.uvPythonsLoading = false;
    }
  }

  async function loadUVFolder(dir) {
    const clean = (dir || '').trim();
    if (!clean) {
      state.uvFolder = null;
      renderUVFolderCards();
      return;
    }
    try {
      const qs = new URLSearchParams({ dir: clean });
      const res = await api(`/api/uv/folder?${qs.toString()}`);
      state.uvFolder = res.folder;
      renderUVFolderCards();
    } catch {
      state.uvFolder = null;
      renderUVFolderCards();
    }
  }

  function formatUVVersionShort(raw) {
    if (!raw) return '未检测到';
    const parts = raw.trim().split(/\s+/);
    if (parts.length >= 2 && parts[0].toLowerCase() === 'uv') {
      return parts[1];
    }
    return parts[0];
  }

  function renderUVOverview() {
    const ov = state.uvOverview;
    if (!ov) return;
    const info = ov.info || {};
    const pill = $('uv-version-pill');
    const errBanner = $('uv-error-banner');

    if (!info.available) {
      pill.textContent = '未安装';
      pill.classList.add('offline');
      errBanner.classList.remove('hidden');
      errBanner.textContent = info.error || '未检测到可用的 uv 命令';
      $('uv-kpi-version-sub').textContent = '未检测到 uv';
      return;
    }

    pill.classList.remove('offline');
    pill.textContent = formatUVVersionShort(info.version);
    errBanner.classList.add('hidden');

    const installed = ov.installed_pythons || [];
    const tools = ov.tools || [];
    $('badge-uv-global').textContent = info.global_pin || info.default_python_version || '—';
    $('badge-uv-python').textContent = String(installed.length);
    $('badge-uv-tools').textContent = String(tools.length);

    $('uv-kpi-version-sub').textContent = info.version ? `uv ${formatUVVersionShort(info.version)}` : 'uv';
    $('uv-kpi-global-pin').textContent = info.global_pin || '未设置';
    $('uv-kpi-default-py').textContent = info.default_python_version || '—';
    $('uv-kpi-installed-count').textContent = String(installed.length);
    $('uv-kpi-cache-size').textContent = info.cache_size || '—';

    $('uv-global-pin-pill').textContent = info.global_pin ? `Pin: ${info.global_pin}` : '未设置';
    $('btn-uv-global-unpin').classList.toggle('hidden', !info.global_pin);

    renderUVInstalledGrid();
    renderUVEnvGrid();
    renderUVFolderCards();
  }

  function renderUVFolderCards() {
    const f = state.uvFolder;
    const hasDir = Boolean(state.currentFolder?.exists);

    // 1. Inside 文件夹版本 tab
    const badge = $('folder-uv-status-badge');
    const metaEl = $('folder-uv-meta');
    const unpinBtn = $('btn-folder-uv-unpin');

    if (!hasDir || !f || !f.exists) {
      badge.textContent = '未选择目录';
      metaEl.innerHTML = '';
      unpinBtn.classList.add('hidden');
    } else {
      const pinBadge = f.pinned_version
        ? `<span class="badge uv">.python-version: ${esc(f.pinned_version)}</span>`
        : `<span class="badge muted">未固定版本</span>`;
      badge.textContent = f.pinned_version ? `Python ${f.pinned_version}` : (f.resolved_version ? `Python ${f.resolved_version}` : '未配置');
      unpinBtn.classList.toggle('hidden', !f.pinned_version);
      if (f.pinned_version && !$('folder-uv-version').value) {
        setComboValue($('folder-uv-version'), f.pinned_version);
      }

      const items = [
        pinBadge,
        f.has_venv
          ? `<span class="badge green">.venv 就绪</span>`
          : `<span class="badge muted">无 .venv</span>`,
        f.has_pyproject ? `<span class="badge cyan">pyproject.toml</span>` : ''
      ];
      if (f.resolved_path) {
        items.push(`<span class="uv-folder-meta-item truncate" title="${esc(f.resolved_path)}"><code class="selectable truncate">${esc(f.resolved_path)}</code></span>`);
      }
      metaEl.innerHTML = items.filter(Boolean).join('');
    }
  }

  function renderUVInstalledGrid() {
    const grid = $('uv-installed-grid');
    const all = state.uvOverview?.installed_pythons || [];
    const q = ($('uv-installed-search')?.value || '').trim().toLowerCase();
    const items = all.filter((py) =>
      !q ||
      (py.version || '').toLowerCase().includes(q) ||
      (py.key || '').toLowerCase().includes(q) ||
      (py.path || '').toLowerCase().includes(q)
    );
    const folderPin = state.uvFolder?.pinned_version || '';
    const hasFolder = Boolean(state.currentFolder?.exists);

    if (items.length === 0) {
      grid.innerHTML = all.length === 0
        ? `<div class="empty-hint">
            <div>暂无已安装 Python</div>
            <div class="empty-hint-actions">
              <button type="button" class="btn uv-primary sm js-switch-tab" data-tab="uv-available">前往可安装版本</button>
            </div>
          </div>`
        : `<div class="empty-hint">无匹配版本</div>`;
      return;
    }

    grid.innerHTML = items.map((py) => {
      const isFolder = Boolean(folderPin) && (py.version === folderPin || py.version.startsWith(`${folderPin}.`));
      const implLabel = (py.implementation || 'cpython').toUpperCase();
      const badges = [`<span class="badge cyan">${esc(implLabel)}</span>`];
      if (py.variant && py.variant !== 'default') {
        badges.push(`<span class="badge purple">${esc(py.variant)}</span>`);
      }
      if (py.is_global_pin) badges.push(`<span class="badge uv">全局默认</span>`);
      if (isFolder) badges.push(`<span class="badge green">当前目录</span>`);

      return `
        <div class="uv-py-card ${py.is_global_pin ? 'is-global' : ''}">
          <div class="uv-py-card-head">
            <div>
              <div class="uv-py-ver">${esc(py.version)}</div>
              <div class="uv-py-key">${esc(py.key)}</div>
            </div>
            <div class="row-actions">${badges.join('')}</div>
          </div>
          <div class="uv-py-path selectable" title="${esc(py.path)}">${esc(py.path)}</div>
          <div class="uv-py-actions">
            <button class="btn secondary xs js-uv-pin-global" data-ver="${esc(py.version)}" ${py.is_global_pin ? 'disabled' : ''}>设为全局</button>
            <button class="btn uv-primary xs js-uv-pin-folder" data-ver="${esc(py.version)}" ${!hasFolder ? 'disabled title="请先选择项目文件夹"' : ''}>切到当前目录</button>
            <button class="btn danger xs js-uv-py-uninstall" data-key="${esc(py.key)}" data-ver="${esc(py.version)}">卸载</button>
          </div>
        </div>`;
    }).join('');
  }

  function renderUVAvailablePythons() {
    const container = $('uv-available-container');
    const all = state.uvPythons || [];
    const impl = state.uvImplFilter;
    const q = ($('uv-python-search').value || '').trim().toLowerCase();
    const showPre = $('uv-opt-prerelease').checked;
    const showFree = $('uv-opt-freethreaded').checked;
    const hasFolder = Boolean(state.currentFolder?.exists);

    const filtered = all.filter((py) => {
      if (impl !== 'all' && (py.implementation || '').toLowerCase() !== impl) return false;
      if (!showPre && py.is_prerelease) return false;
      if (!showFree && py.variant && py.variant !== 'default') return false;
      if (q && !py.version.toLowerCase().includes(q) && !py.key.toLowerCase().includes(q)) return false;
      return true;
    });

    if (filtered.length === 0) {
      container.innerHTML = `<div class="empty-hint">没有匹配的 Python 版本，请调整筛选条件</div>`;
      return;
    }

    const slice = filtered.slice(0, 150);
    const rows = slice.map((py) => {
      const implLabel = (py.implementation || 'cpython').toUpperCase();
      const variantTag = py.variant && py.variant !== 'default'
        ? `<span class="badge purple">${esc(py.variant)}</span>` : '';
      const statusBadges = [];
      if (py.installed) statusBadges.push(`<span class="badge green">已安装</span>`);
      if (py.is_global_pin) statusBadges.push(`<span class="badge uv">全局默认</span>`);
      if (py.is_folder_pin) statusBadges.push(`<span class="badge cyan">当前目录</span>`);
      if (py.is_prerelease) statusBadges.push(`<span class="badge amber">预发布</span>`);

      const installTarget = py.variant && py.variant !== 'default' ? py.key : py.version;
      return `
        <tr>
          <td>
            <div class="ver-pill">${esc(py.version)}</div>
            <div class="ver-req">${esc(py.key)}</div>
          </td>
          <td><div class="row-actions"><span class="badge muted">${esc(implLabel)}</span>${variantTag}</div></td>
          <td><div class="row-actions">${statusBadges.join('') || '<span class="ver-req">可下载</span>'}</div></td>
          <td>
            <div class="row-actions">
              <button class="btn ghost xs js-uv-py-install" data-ver="${esc(installTarget)}">${py.installed ? '重装' : '安装'}</button>
              <button class="btn secondary xs js-uv-py-install-default" data-ver="${esc(installTarget)}">设为全局</button>
              <button class="btn uv-primary xs js-uv-py-install-folder" data-ver="${esc(installTarget)}" ${!hasFolder ? 'disabled title="请先选择项目文件夹"' : ''}>应用到当前目录</button>
            </div>
          </td>
        </tr>`;
    }).join('');

    container.innerHTML = `
      <table class="data-table">
        <thead>
          <tr>
            <th>Python 版本</th>
            <th>实现 / 变体</th>
            <th>状态</th>
            <th>一键操作</th>
          </tr>
        </thead>
        <tbody>${rows}</tbody>
      </table>`;
  }

  function renderUVEnvGrid() {
    const grid = $('uv-env-grid');
    const info = state.uvOverview?.info;
    if (!info) {
      grid.innerHTML = '';
      return;
    }
    const entries = [
      ['uv 可执行文件', info.binary_path || 'uv', false],
      ['Python 安装目录 (uv python dir)', info.python_dir || '—', true],
      ['全局工具目录 (uv tool dir)', info.tool_dir || '—', true],
      ['缓存目录 (uv cache dir)', info.cache_dir || '—', true],
      ['当前默认 Python 路径', info.default_python_path || '—', false]
    ];
    grid.innerHTML = entries.map(([k, v, canOpen]) => {
      const valid = v && v !== '—';
      return `
      <div class="env-row">
        <div class="row-actions" style="justify-content:space-between">
          <div class="env-key">${esc(k)}</div>
          <div class="row-actions">
            ${valid ? `<button class="btn ghost xs js-copy-text" data-copy="${esc(v)}">复制</button>` : ''}
            ${canOpen && valid ? `<button class="btn ghost xs js-open-dir" data-dir="${esc(v)}">打开目录</button>` : ''}
          </div>
        </div>
        <div class="env-val selectable">${esc(v)}</div>
      </div>`;
    }).join('');
  }

  function renderUVTools() {
    const tools = state.uvOverview?.tools || [];
    $('uv-tools-count-badge').textContent = `${tools.length} 个已安装`;
    $('badge-uv-tools').textContent = String(tools.length);
    const installedNames = new Set(tools.map((t) => t.name.toLowerCase()));

    const grid = $('uv-tools-grid');
    if (tools.length === 0) {
      grid.innerHTML = `<div class="empty-hint">暂无已安装工具</div>`;
    } else {
      grid.innerHTML = tools.map((t) => {
        const bins = (t.executables || []).map((b) => `<span class="badge muted mono">${esc(b)}</span>`).join('');
        return `
          <div class="uv-tool-card">
            <div class="uv-tool-head">
              <span class="uv-tool-name">${esc(t.name)}</span>
              <span class="badge uv mono">v${esc(t.version)}</span>
            </div>
            ${t.python ? `<div class="ver-req">Python ${esc(t.python)}</div>` : ''}
            ${bins ? `<div class="uv-tool-bins">${bins}</div>` : ''}
            <div class="uv-py-actions">
              <button class="btn secondary xs js-uv-tool-upgrade" data-name="${esc(t.name)}">升级</button>
              <button class="btn danger xs js-uv-tool-uninstall" data-name="${esc(t.name)}">卸载</button>
            </div>
          </div>`;
      }).join('');
    }

    $('uv-starter-grid').innerHTML = UV_STARTER_TOOLS.map((s) => {
      const done = installedNames.has(s.name.toLowerCase());
      return `
        <div class="uv-starter-card">
          <div class="uv-starter-head">
            <span class="uv-tool-name">${esc(s.name)}</span>
            ${done
              ? `<span class="badge green">已安装</span>`
              : `<button class="btn uv-primary xs js-uv-tool-quick-install" data-name="${esc(s.name)}">安装</button>`}
          </div>
          <div class="uv-starter-desc">${esc(s.desc)}</div>
        </div>`;
    }).join('');
  }

  async function loadRegistry(query, refresh = false) {
    const reqSeq = ++state.registryReqSeq;
    try {
      const qs = new URLSearchParams();
      if (query) qs.set('q', query);
      if (refresh) qs.set('refresh', '1');
      const res = await api(`/api/registry?${qs.toString()}`);
      if (reqSeq !== state.registryReqSeq) return;
      state.registryItems = res.items || [];
      state.registryTotal = res.total || 0;
      $('badge-registry').textContent = state.registryTotal > 0 ? `${state.registryTotal}` : '2400+';
      renderRegistryList(query);
    } catch (err) {
      if (reqSeq !== state.registryReqSeq) return;
      $('registry-list').innerHTML = `<div class="empty-hint">加载工具目录失败：${esc(err.message)}</div>`;
    }
  }

  async function loadRemoteVersions(tool, refresh = false) {
    const t = (tool || '').trim();
    if (!t) return;
    const reqSeq = ++state.remoteReqSeq;
    state.selectedTool = t;
    state.remoteLimit = 120;
    state.remoteLoading = true;
    $('remote-current-tool').textContent = t;
    $('remote-summary').textContent = '加载中...';
    $('remote-versions-container').innerHTML = `<div class="empty-hint">正在查询远程版本...</div>`;
    highlightSelectedTool();

    try {
      const qs = new URLSearchParams({
        tool: t,
        prerelease: $('remote-prerelease').checked ? '1' : '0'
      });
      if (refresh) qs.set('refresh', '1');
      if (state.currentFolder?.exists) {
        qs.set('dir', state.currentFolder.dir);
      }
      const res = await api(`/api/remote?${qs.toString()}`);
      if (reqSeq !== state.remoteReqSeq) return;
      state.remoteVersions = res.versions || [];
      $('remote-summary').textContent = `共 ${res.total} 个版本`;
      renderRemoteVersions();
    } catch (err) {
      if (reqSeq !== state.remoteReqSeq) return;
      state.remoteVersions = [];
      $('remote-summary').textContent = '查询失败';
      $('remote-versions-container').innerHTML = `<div class="empty-hint">${esc(err.message)}</div>`;
    } finally {
      if (reqSeq === state.remoteReqSeq) {
        state.remoteLoading = false;
      }
    }
  }

  // ---------- Actions & Task Polling ----------

  async function startAction(endpoint, payload, toastMsg) {
    try {
      const task = await api(endpoint, { method: 'POST', body: payload });
      if (toastMsg) showToast(toastMsg, 'info');
      state.runningTaskIds.add(task.id);
      openDrawer(true);
      await pollTasks(true);
      ensurePolling();
    } catch (err) {
      showToast(err.message, 'error');
    }
  }

  function ensurePolling() {
    if (state.pollTimer) return;
    state.pollTimer = setInterval(() => pollTasks(false), 450);
  }

  async function pollTasks(force = false) {
    try {
      const url = (!force && state.tasksRevision > 0)
        ? `/api/tasks?since=${state.tasksRevision}`
        : '/api/tasks';
      const res = await api(url);
      if (typeof res.revision === 'number') {
        state.tasksRevision = res.revision;
      }
      if (res.unchanged) {
        if (state.runningTaskIds.size === 0 && state.pollTimer) {
          clearInterval(state.pollTimer);
          state.pollTimer = null;
        }
        return;
      }

      const list = res.tasks || [];
      state.tasks = list;
      renderTasks();

      const stillRunning = new Set();
      const finishedEngines = new Set();
      let anyFinishedJustNow = false;
      for (const t of list) {
        if (t.status === 'running') {
          stillRunning.add(t.id);
        } else if (state.runningTaskIds.has(t.id)) {
          anyFinishedJustNow = true;
          finishedEngines.add(t.engine || 'general');
          if (t.status === 'success') {
            showToast(`完成：${t.title}`, 'success');
          } else {
            showToast(`失败：${t.title}`, 'error');
          }
        }
      }
      state.runningTaskIds = stillRunning;

      if (anyFinishedJustNow) {
        await refreshAfterMutation(finishedEngines);
      }
      if (stillRunning.size === 0 && state.pollTimer) {
        clearInterval(state.pollTimer);
        state.pollTimer = null;
      }
    } catch {
      // ignore transient poll failure
    }
  }

  async function refreshAfterMutation(engines) {
    const refreshAll = !engines || engines.size === 0 || engines.has('general');
    const refreshMise = refreshAll || engines.has('mise');
    const refreshUv = refreshAll || engines.has('uv');

    const jobs = [];
    if (refreshMise) jobs.push(loadOverview());
    if (refreshUv) jobs.push(loadUVOverview(true));
    await Promise.all(jobs);

    if (state.currentFolder?.dir) {
      if (refreshMise) {
        await loadFolder(state.currentFolder.dir, false);
      } else if (refreshUv && state.currentFolder.exists) {
        await loadUVFolder(state.currentFolder.dir);
      }
    }
    if (refreshMise && state.tab === 'available' && state.selectedTool) {
      await loadRemoteVersions(state.selectedTool, false);
    }
    if (refreshUv && state.uvPythonsLoaded) {
      await loadUVPythons();
    }
  }

  // ---------- Renderers ----------

  function renderOverview() {
    const ov = state.overview;
    if (!ov) return;

    const errBanner = $('mise-error-banner');
    const misePill = $('mise-version-pill');
    if (!ov.mise_available) {
      errBanner.classList.remove('hidden');
      errBanner.textContent = `未检测到可用的 mise 命令：${ov.mise_error || '请确认 mise 已安装并加入 PATH'}`;
      misePill.textContent = '未检测到';
      misePill.classList.add('offline');
      return;
    }
    errBanner.classList.add('hidden');
    misePill.classList.remove('offline');
    const verShort = (ov.doctor?.version || '').split(' ')[0] || 'ready';
    misePill.textContent = verShort;

    $('badge-global').textContent = String(ov.global_tools.length);
    $('badge-installed').textContent = String(ov.installed_tools.length);

    renderOverviewKPIs();
    renderGlobalToolsTable();
    renderDoctorEnv();
  }

  function renderOverviewKPIs() {
    const ov = state.overview;
    if (ov) {
      $('kpi-global-count').textContent = String(ov.global_tools.length);
      $('kpi-installed-count').textContent = String(ov.installed_tools.length);
      const uniqueTools = new Set(ov.installed_tools.map((x) => x.tool)).size;
      $('kpi-installed-tools-sub').textContent = `${uniqueTools} 个不同工具`;
      $('kpi-prunable-count').textContent = String(ov.prunable_tools.length);
      $('installed-prunable-badge').textContent = String(ov.prunable_tools.length);
    }
    if (state.currentFolder?.exists) {
      const name = baseName(state.currentFolder.dir);
      $('kpi-folder-name').textContent = name;
      $('kpi-folder-path').textContent = state.currentFolder.dir;
      $('badge-folder').textContent = name;
    } else {
      $('kpi-folder-name').textContent = '未选择';
      $('kpi-folder-path').textContent = '点击选择';
      $('badge-folder').textContent = '未选';
    }
  }

  function renderGlobalToolsTable() {
    const container = $('global-tools-container');
    const globals = state.overview?.global_tools || [];
    const installedMap = getInstalledVersionsMap();

    if (globals.length === 0) {
      container.innerHTML = `
        <div class="empty-hint">
          <div>暂无全局默认版本</div>
          <div class="empty-hint-actions">
            <button type="button" class="btn secondary sm js-switch-tab" data-tab="installed">已安装版本</button>
            <button type="button" class="btn primary sm js-switch-tab" data-tab="available">可安装版本</button>
          </div>
        </div>`;
      return;
    }

    const rows = globals.map((item) => {
      const outdated = state.outdatedMap.get((item.tool || '').toLowerCase());
      const hasUpdate = Boolean(outdated && outdated.latest && outdated.latest !== item.version);
      const statusBadge = item.installed
        ? `<span class="badge green">已安装</span>`
        : `<span class="badge amber">未安装</span>`;
      const updateBadge = hasUpdate
        ? `<span class="badge cyan" title="发现新版本 ${esc(outdated.latest)}">可升级 ${esc(outdated.latest)}</span>`
        : '';
      const reqNote = item.requested_version && item.requested_version !== item.version
        ? `<div class="ver-req">配置请求: ${esc(item.requested_version)}</div>` : '';

      return `
        <tr>
          <td class="tool-name-cell">${esc(item.tool)}</td>
          <td>
            <div class="ver-pill">${esc(item.version)}</div>
            ${reqNote}
          </td>
          <td><div class="row-actions">${statusBadge}${updateBadge}</div></td>
          <td>
            <div class="switch-inline">
              ${renderVersionCSelect('global', item.tool, item.version, item.requested_version, installedMap)}
              <button class="btn secondary sm js-global-switch" data-tool="${esc(item.tool)}">切换</button>
            </div>
          </td>
          <td>
            <div class="row-actions">
              ${hasUpdate ? `<button class="btn primary xs js-upgrade-global" data-tool="${esc(item.tool)}" data-ver="${esc(outdated.latest)}">升级</button>` : ''}
              ${!item.installed ? `<button class="btn primary xs js-install-one" data-tool="${esc(item.tool)}" data-ver="${esc(item.requested_version || item.version)}">安装</button>` : ''}
              <button class="btn ghost xs js-jump-remote" data-tool="${esc(item.tool)}">全部版本</button>
              <button class="btn danger xs js-global-unuse" data-tool="${esc(item.tool)}">移除全局</button>
            </div>
          </td>
        </tr>`;
    }).join('');

    container.innerHTML = `
      <table class="data-table">
        <thead>
          <tr>
            <th>工具</th>
            <th>当前版本</th>
            <th>状态</th>
            <th>切换版本</th>
            <th>操作</th>
          </tr>
        </thead>
        <tbody>${rows}</tbody>
      </table>`;
  }

  async function copyText(text) {
    const val = String(text || '').trim();
    if (!val || val === '—') return;
    try {
      if (navigator.clipboard && navigator.clipboard.writeText) {
        await navigator.clipboard.writeText(val);
      } else {
        const ta = document.createElement('textarea');
        ta.value = val;
        ta.style.position = 'fixed';
        ta.style.opacity = '0';
        document.body.appendChild(ta);
        ta.select();
        document.execCommand('copy');
        ta.remove();
      }
      showToast('已复制到剪贴板', 'success');
    } catch {
      showToast('复制失败', 'error');
    }
  }

  let confirmCallback = null;

  function openConfirmModal({ title = '确认操作', message = '', detail = '', okText = '确认', okClass = 'danger-solid', onConfirm }) {
    closeDropdown();
    $('confirm-modal-title').textContent = title;
    $('confirm-modal-message').textContent = message;
    const detailEl = $('confirm-modal-detail');
    detailEl.textContent = detail || '';
    detailEl.classList.toggle('hidden', !detail);
    const okBtn = $('btn-confirm-ok');
    okBtn.textContent = okText;
    okBtn.className = `btn ${okClass}`;
    confirmCallback = onConfirm || null;
    $('confirm-modal-backdrop').classList.remove('hidden');
  }

  function closeConfirmModal() {
    $('confirm-modal-backdrop').classList.add('hidden');
    confirmCallback = null;
  }

  function renderDoctorEnv() {
    const grid = $('doctor-env-grid');
    const doc = state.overview?.doctor;
    const entries = [];
    if (state.appVersion) {
      entries.push({
        label: 'EnvMgr 版本',
        value: `v${state.appVersion}`,
        canOpen: false,
        canOpenFile: false
      });
    }
    if (state.configFile) {
      const configDir = state.configFile.replace(/[\\/][^\\/]+$/, '');
      entries.push({
        label: 'EnvMgr 配置文件',
        value: state.configFile,
        openDir: configDir,
        canOpen: Boolean(configDir),
        canOpenFile: true
      });
    }
    if (doc) {
      entries.push(
        { label: 'mise 可执行文件', value: doc.binary_path || 'mise', canOpen: false, canOpenFile: false },
        { label: '全局配置文件', value: doc.global_config_path || '—', canOpen: false, canOpenFile: Boolean(doc.global_config_path) },
        { label: '配置目录 (config)', value: doc.dirs?.config || '—', canOpen: true, canOpenFile: false },
        { label: '安装数据目录 (data)', value: doc.dirs?.data || '—', canOpen: true, canOpenFile: false },
        { label: 'Shims 目录', value: doc.dirs?.shims || '—', canOpen: true, canOpenFile: false },
        { label: '缓存目录 (cache)', value: doc.dirs?.cache || '—', canOpen: true, canOpenFile: false }
      );
    }
    if (entries.length === 0) {
      grid.innerHTML = '';
      return;
    }
    grid.innerHTML = entries.map(({ label, value, openDir, canOpen, canOpenFile }) => {
      const valid = value && value !== '—';
      const dirTarget = openDir || value;
      return `
      <div class="env-row">
        <div class="row-actions" style="justify-content:space-between">
          <div class="env-key">${esc(label)}</div>
          <div class="row-actions">
            ${valid ? `<button class="btn ghost xs js-copy-text" data-copy="${esc(value)}">复制</button>` : ''}
            ${canOpenFile && valid ? `<button class="btn ghost xs js-open-file" data-path="${esc(value)}">打开文件</button>` : ''}
            ${canOpen && dirTarget && dirTarget !== '—' ? `<button class="btn ghost xs js-open-dir" data-dir="${esc(dirTarget)}">打开目录</button>` : ''}
          </div>
        </div>
        <div class="env-val selectable">${esc(value)}</div>
      </div>`;
    }).join('');
  }

  function renderRecentFolders() {
    const listEl = $('recent-folders-list');
    const folders = state.appState?.recent_folders || [];
    const activeDir = (state.currentFolder?.dir || '').toLowerCase();

    if (folders.length === 0) {
      listEl.innerHTML = `<div class="empty-hint small">暂无快捷文件夹</div>`;
      return;
    }

    listEl.innerHTML = folders.map((f) => {
      const isActive = f.path.toLowerCase() === activeDir;
      return `
        <div class="recent-item ${isActive ? 'active' : ''} ${f.pinned ? 'pinned' : ''}" data-dir="${esc(f.path)}">
          <div class="recent-info">
            <div class="recent-name truncate">${f.pinned ? '★ ' : ''}${esc(f.name)}</div>
            <div class="recent-path truncate" title="${esc(f.path)}">${esc(f.path)}</div>
          </div>
          <div class="recent-actions">
            <button class="btn-icon js-pin-folder" data-dir="${esc(f.path)}" title="${f.pinned ? '取消置顶' : '置顶'}">${f.pinned ? '★' : '☆'}</button>
            <button class="btn-icon js-remove-folder" data-dir="${esc(f.path)}" title="从历史移除">×</button>
          </div>
        </div>`;
    }).join('');
  }

  function renderFolderView() {
    const f = state.currentFolder;
    const untrustedBanner = $('folder-untrusted-banner');
    const emptyState = $('folder-empty-state');
    const detailWrap = $('folder-detail-wrap');

    if (!f || !f.exists) {
      untrustedBanner.classList.add('hidden');
      emptyState.classList.remove('hidden');
      detailWrap.classList.add('hidden');
      $('folder-meta-info').textContent = f ? `目录不存在：${f.dir}` : '未选择文件夹';
      return;
    }

    emptyState.classList.add('hidden');
    detailWrap.classList.remove('hidden');

    const localCfgCount = (f.configs || []).filter((c) => !c.is_global).length;
    $('folder-meta-info').textContent = `${f.tools.length} 个工具 · ${localCfgCount} 个本地配置`;

    if (f.untrusted) {
      untrustedBanner.classList.remove('hidden');
      $('folder-untrusted-detail').textContent = f.untrusted_message || '信任后可读取和切换该目录版本';
    } else {
      untrustedBanner.classList.add('hidden');
    }

    const missingCount = (f.tools || []).filter((t) => !t.installed).length;
    const installAllBtn = $('btn-folder-install-all');
    if (missingCount > 0 && !f.untrusted) {
      installAllBtn.classList.remove('hidden');
      installAllBtn.textContent = `安装缺失版本 (${missingCount})`;
    } else {
      installAllBtn.classList.add('hidden');
    }

    const toolsContainer = $('folder-tools-container');
    const installedMap = getInstalledVersionsMap();

    if (f.untrusted) {
      toolsContainer.innerHTML = `<div class="empty-hint">请先信任该目录</div>`;
    } else if (!f.tools || f.tools.length === 0) {
      toolsContainer.innerHTML = `<div class="empty-hint">暂无生效工具，可在下方添加</div>`;
    } else {
      const rows = f.tools.map((item) => {
        const sourceBadge = item.is_global
          ? `<span class="badge muted" title="${esc(item.source?.path || '')}">继承全局</span>`
          : `<span class="badge green" title="${esc(item.source?.path || '')}">目录配置</span>`;
        const installBadge = item.installed
          ? `<span class="badge blue">已安装</span>`
          : `<span class="badge amber">未安装</span>`;
        const reqNote = item.requested_version && item.requested_version !== item.version
          ? `<div class="ver-req">配置请求: ${esc(item.requested_version)}</div>` : '';
        const srcPath = item.source?.path ? `<div class="ver-req truncate" style="max-width:200px" title="${esc(item.source.path)}">${esc(baseName(item.source.path))}</div>` : '';

        return `
          <tr>
            <td class="tool-name-cell">${esc(item.tool)}</td>
            <td>
              <div class="ver-pill">${esc(item.version)}</div>
              ${reqNote}
            </td>
            <td>
              <div class="row-actions">${sourceBadge}${installBadge}</div>
              ${srcPath}
            </td>
            <td>
              <div class="switch-inline">
                ${renderVersionCSelect('folder', item.tool, item.version, item.requested_version, installedMap)}
                <button class="btn primary sm js-folder-switch" data-tool="${esc(item.tool)}">切换</button>
              </div>
            </td>
            <td>
              <div class="row-actions">
                ${!item.installed ? `<button class="btn secondary xs js-install-one" data-tool="${esc(item.tool)}" data-ver="${esc(item.requested_version || item.version)}">安装</button>` : ''}
                <button class="btn ghost xs js-jump-remote" data-tool="${esc(item.tool)}">远程版本</button>
                ${!item.is_global ? `<button class="btn danger xs js-folder-unuse" data-tool="${esc(item.tool)}" data-source="${esc(item.source?.path || '')}">移出目录</button>` : ''}
              </div>
            </td>
          </tr>`;
      }).join('');

      toolsContainer.innerHTML = `
        <table class="data-table">
          <thead>
            <tr>
              <th>工具</th>
              <th>生效版本</th>
              <th>状态</th>
              <th>切换版本</th>
              <th>操作</th>
            </tr>
          </thead>
          <tbody>${rows}</tbody>
        </table>`;
    }

    // Config chain list
    const cfgListEl = $('folder-configs-list');
    if (!f.configs || f.configs.length === 0) {
      cfgListEl.innerHTML = `<div class="empty-hint small">暂无配置文件</div>`;
    } else {
      cfgListEl.innerHTML = f.configs.map((c) => {
        const tag = c.is_global
          ? `<span class="badge muted">全局</span>`
          : c.in_folder
            ? `<span class="badge green">本目录</span>`
            : `<span class="badge purple">上级目录</span>`;
        const toolsText = c.tools && c.tools.length ? c.tools.join(', ') : '无工具项';
        return `
          <div class="config-item">
            <div class="config-item-head">
              <div class="config-item-left">
                ${tag}
                <span class="config-name">${esc(baseName(c.path))}</span>
              </div>
              <span class="config-tools">${esc(toolsText)}</span>
            </div>
            <div class="config-path selectable">${esc(c.path)}</div>
          </div>`;
      }).join('');
    }

    // Local config preview & collapsible summary
    const cfgTotal = (f.configs || []).length;
    const summaryMeta = $('folder-configs-summary-meta');
    const previewEl = $('folder-config-preview');
    const openCfgBtn = $('btn-folder-open-config');
    if (f.local_config_path) {
      const cfgName = baseName(f.local_config_path);
      $('folder-config-preview-title').textContent = `本地配置：${cfgName}`;
      previewEl.textContent = f.local_config_content || '(空文件)';
      previewEl.classList.remove('is-empty');
      if (summaryMeta) summaryMeta.textContent = `${cfgTotal} 个生效配置 · ${cfgName}`;
      if (openCfgBtn) {
        openCfgBtn.dataset.path = f.local_config_path;
        openCfgBtn.classList.remove('hidden');
      }
    } else {
      $('folder-config-preview-title').textContent = '本地配置预览';
      previewEl.textContent = '暂无本地配置文件';
      previewEl.classList.add('is-empty');
      if (summaryMeta) summaryMeta.textContent = `${cfgTotal} 个生效配置 · 无本地配置`;
      if (openCfgBtn) {
        openCfgBtn.dataset.path = '';
        openCfgBtn.classList.add('hidden');
      }
    }
  }

  function renderInstalled() {
    const container = $('installed-tools-container');
    const all = state.overview?.installed_tools || [];
    const q = ($('installed-search').value || '').trim().toLowerCase();
    const folderSet = getFolderActiveSet();
    const hasFolder = Boolean(state.currentFolder?.exists);

    const filtered = all.filter((item) =>
      !q ||
      item.tool.toLowerCase().includes(q) ||
      item.version.toLowerCase().includes(q)
    );

    if (filtered.length === 0) {
      container.innerHTML = `<div class="empty-hint">${all.length === 0 ? '暂无已安装版本' : '无匹配版本'}</div>`;
      return;
    }

    const grouped = new Map();
    for (const item of filtered) {
      if (!grouped.has(item.tool)) grouped.set(item.tool, []);
      grouped.get(item.tool).push(item);
    }

    let html = '';
    for (const [tool, items] of grouped.entries()) {
      const rows = items.map((item) => {
        const isFolderActive = folderSet.has(`${item.tool.toLowerCase()}@${item.version}`);
        const badges = [];
        if (item.is_global) badges.push(`<span class="badge blue">全局默认</span>`);
        if (isFolderActive) badges.push(`<span class="badge green">当前目录生效</span>`);
        if (item.is_prunable) badges.push(`<span class="badge amber">可清理</span>`);
        if (badges.length === 0) badges.push(`<span class="badge muted">已安装</span>`);

        return `
          <tr>
            <td class="ver-pill">${esc(item.version)}</td>
            <td><div class="row-actions">${badges.join('')}</div></td>
            <td class="ver-req truncate" style="max-width:280px" title="${esc(item.install_path)}">${esc(item.install_path)}</td>
            <td>
              <div class="row-actions">
                <button class="btn secondary xs js-set-global" data-tool="${esc(item.tool)}" data-ver="${esc(item.version)}" ${item.is_global ? 'disabled' : ''}>设为全局</button>
                <button class="btn primary xs js-set-folder" data-tool="${esc(item.tool)}" data-ver="${esc(item.version)}" ${!hasFolder ? 'disabled title="请先在文件夹版本中选择目录"' : ''}>切到当前目录</button>
                <button class="btn danger xs js-uninstall-one" data-tool="${esc(item.tool)}" data-ver="${esc(item.version)}">卸载</button>
              </div>
            </td>
          </tr>`;
      }).join('');

      html += `
        <div class="installed-group">
          <div class="installed-group-head">
            <div class="installed-group-name">
              <span>${esc(tool)}</span>
              <span class="badge muted">${items.length} 个版本</span>
            </div>
            <button class="btn ghost xs js-jump-remote" data-tool="${esc(tool)}">安装更多版本</button>
          </div>
          <table class="data-table">
            <tbody>${rows}</tbody>
          </table>
        </div>`;
    }
    container.innerHTML = html;
  }

  function renderRegistryList(query) {
    const listEl = $('registry-list');
    const items = state.registryItems || [];
    const trimmed = (query || '').trim();
    const lowQ = trimmed.toLowerCase();
    let html = '';

    // Allow directly querying a custom specifier (e.g., aqua:owner/repo, github:owner/repo).
    if (trimmed && !items.some((i) => i.short.toLowerCase() === lowQ)) {
      const fav = isFavoriteTool(trimmed);
      html += `
        <div class="catalog-item js-pick-tool" data-tool="${esc(trimmed)}">
          <div class="catalog-item-main">
            <div class="catalog-item-name">直接查询：${esc(trimmed)}</div>
            <div class="catalog-item-desc">支持自定义 backend（如 aqua: / github: / npm: / cargo:）</div>
          </div>
          <button type="button" class="fav-star-btn ${fav ? 'is-fav' : ''} js-toggle-fav-tool" data-tool="${esc(trimmed)}" title="${fav ? '取消收藏' : '收藏并置顶'}">${fav ? '★' : '☆'}</button>
        </div>`;
    }

    // Put favorited tools at the very top of the catalog list!
    const favTools = getFavoriteTools();
    const favOrder = new Map(favTools.map((t, i) => [t.toLowerCase(), i]));
    const itemByLow = new Map(items.map((it) => [it.short.toLowerCase(), it]));
    const ordered = [];
    const seen = new Set();

    for (const favName of favTools) {
      const low = favName.toLowerCase();
      if (lowQ && !low.includes(lowQ)) continue;
      const existing = itemByLow.get(low);
      ordered.push(existing || { short: favName, description: '已收藏工具' });
      seen.add(low);
    }
    for (const it of items) {
      const low = it.short.toLowerCase();
      if (seen.has(low)) continue;
      seen.add(low);
      ordered.push(it);
    }

    if (ordered.length === 0 && !html) {
      listEl.innerHTML = `<div class="empty-hint small">未找到匹配工具</div>`;
      return;
    }

    html += ordered.map((item) => {
      const active = item.short === state.selectedTool ? 'active' : '';
      const fav = favOrder.has(item.short.toLowerCase());
      const desc = item.description || (item.backends ? item.backends[0] : '');
      return `
        <div class="catalog-item js-pick-tool ${active}" data-tool="${esc(item.short)}">
          <div class="catalog-item-main">
            <div class="catalog-item-name">${esc(item.short)}</div>
            <div class="catalog-item-desc">${esc(desc)}</div>
          </div>
          <button type="button" class="fav-star-btn ${fav ? 'is-fav' : ''} js-toggle-fav-tool" data-tool="${esc(item.short)}" title="${fav ? '取消收藏' : '收藏并置顶'}">${fav ? '★' : '☆'}</button>
        </div>`;
    }).join('');

    listEl.innerHTML = html;
  }

  function highlightSelectedTool() {
    document.querySelectorAll('.js-pick-tool').forEach((el) => {
      el.classList.toggle('active', el.dataset.tool === state.selectedTool);
    });
    document.querySelectorAll('#popular-tools-chips .chip').forEach((el) => {
      el.classList.toggle('active', el.dataset.tool === state.selectedTool);
    });
  }

  function renderRemoteFolderHint() {
    const hint = $('remote-folder-hint');
    if (state.currentFolder?.exists) {
      hint.innerHTML = `当前目录：<code class="selectable">${esc(state.currentFolder.dir)}</code>`;
    } else {
      hint.textContent = '';
    }
  }

  function renderRemoteVersions() {
    const container = $('remote-versions-container');
    const filter = ($('remote-version-filter').value || '').trim().toLowerCase();
    const hasFolder = Boolean(state.currentFolder?.exists);

    const filtered = state.remoteVersions.filter((v) => !filter || v.version.toLowerCase().includes(filter));
    if (filtered.length === 0) {
      container.innerHTML = `<div class="empty-hint">没有匹配的版本号</div>`;
      return;
    }

    const slice = filtered.slice(0, state.remoteLimit);
    const rows = slice.map((item) => {
      const badges = [];
      if (item.installed) badges.push(`<span class="badge green">已安装</span>`);
      if (item.is_global) badges.push(`<span class="badge blue">全局默认</span>`);
      if (item.is_folder_active) badges.push(`<span class="badge purple">当前目录</span>`);

      return `
        <tr>
          <td class="ver-pill">${esc(item.version)}</td>
          <td class="ver-req">${esc(formatDate(item.created_at))}</td>
          <td><div class="row-actions">${badges.join('') || '<span class="ver-req">未安装</span>'}</div></td>
          <td>
            <div class="row-actions">
              <button class="btn ghost xs js-install-one" data-tool="${esc(state.selectedTool)}" data-ver="${esc(item.version)}">${item.installed ? '重装' : '安装'}</button>
              <button class="btn secondary xs js-set-global" data-tool="${esc(state.selectedTool)}" data-ver="${esc(item.version)}">设为全局</button>
              <button class="btn primary xs js-set-folder" data-tool="${esc(state.selectedTool)}" data-ver="${esc(item.version)}" ${!hasFolder ? 'disabled title="请先选择文件夹"' : ''}>应用到目录</button>
            </div>
          </td>
        </tr>`;
    }).join('');

    const moreBtn = filtered.length > slice.length
      ? `<div style="text-align:center;padding:12px"><button class="btn ghost sm" id="btn-remote-load-more">显示更多（已展示 ${slice.length} / ${filtered.length}）</button></div>`
      : '';

    container.innerHTML = `
      <table class="data-table">
        <thead>
          <tr>
            <th>版本</th>
            <th>发布日期</th>
            <th>状态</th>
            <th>操作</th>
          </tr>
        </thead>
        <tbody>${rows}</tbody>
      </table>
      ${moreBtn}`;
  }

  function renderTasks() {
    const tasks = state.tasks || [];
    const running = tasks.filter((t) => t.status === 'running');
    $('drawer-task-count').textContent = String(tasks.length);

    const statusClass = running.length > 0
      ? 'running'
      : tasks[0]?.status === 'error'
        ? 'error'
        : tasks[0]?.status === 'success'
          ? 'success'
          : 'idle';

    $('drawer-status-dot').className = `dot ${statusClass}`;
    $('drawer-header-dot').className = `dot ${statusClass}`;
    $('drawer-active-summary').textContent = running.length > 0
      ? `正在执行：${running[0].title} (${running.length} 个运行中)`
      : tasks.length > 0
        ? `最近：${tasks[0].title}`
        : '空闲';

    const body = $('task-list-body');
    if (tasks.length === 0) {
      body.innerHTML = `<div class="empty-hint">暂无任务记录</div>`;
      return;
    }

    const prevScroll = new Map();
    body.querySelectorAll('.task-item[data-task-id]').forEach((item) => {
      const pre = item.querySelector('.task-logs');
      if (!pre) return;
      const nearBottom = pre.scrollHeight - pre.scrollTop - pre.clientHeight < 28;
      prevScroll.set(item.dataset.taskId, { top: pre.scrollTop, nearBottom });
    });

    body.innerHTML = tasks.map((t) => {
      const statusLabel = t.status === 'running' ? '执行中...' : t.status === 'success' ? '已完成' : '失败';
      const cancelBtn = t.status === 'running'
        ? `<button type="button" class="btn danger xs js-cancel-task" data-id="${esc(t.id)}">取消</button>`
        : '';
      return `
        <div class="task-item" data-task-id="${esc(t.id)}">
          <div class="task-item-head">
            <div class="task-item-title">
              <span class="dot ${t.status}"></span>
              <span>${esc(t.title)}</span>
            </div>
            <div class="task-item-actions">
              ${cancelBtn}
              <span class="badge ${t.status === 'running' ? 'blue' : t.status === 'success' ? 'green' : 'red'}">${statusLabel}</span>
            </div>
          </div>
          <pre class="task-logs selectable">${esc((t.logs || []).join('\n'))}</pre>
        </div>`;
    }).join('');

    // Preserve user scroll position if scrolled up; follow tail when near bottom or newly started.
    body.querySelectorAll('.task-item[data-task-id]').forEach((item, idx) => {
      const pre = item.querySelector('.task-logs');
      if (!pre) return;
      const saved = prevScroll.get(item.dataset.taskId);
      if (saved && !saved.nearBottom) {
        pre.scrollTop = saved.top;
      } else if (tasks[idx]?.status === 'running' || saved?.nearBottom) {
        pre.scrollTop = pre.scrollHeight;
      }
    });
  }

  function openDrawer(forceOpen) {
    const drawer = $('task-drawer');
    if (forceOpen === true) {
      drawer.classList.remove('collapsed');
    } else if (forceOpen === false) {
      drawer.classList.add('collapsed');
    } else {
      drawer.classList.toggle('collapsed');
    }
  }

  function renderFavoriteChips() {
    const favs = getFavoriteTools();
    const popEl = $('popular-tools-chips');
    const folderEl = $('folder-quick-chips');
    if (favs.length === 0) {
      popEl.innerHTML = `<span class="ver-req">点击工具右侧 ☆ 可收藏并置顶</span>`;
      folderEl.innerHTML = '';
      return;
    }
    popEl.innerHTML = favs.map((t) =>
      `<button class="chip ${t === state.selectedTool ? 'active' : ''}" data-tool="${esc(t)}">★ ${esc(t)}</button>`
    ).join('');
    folderEl.innerHTML = favs.map((t) =>
      `<button class="chip js-folder-chip" data-tool="${esc(t)}">★ ${esc(t)}</button>`
    ).join('');
  }

  function bindCombobox(inputId, openFn) {
    const input = $(inputId);
    if (!input) return;
    syncComboHasValue(input);
    input.addEventListener('focus', () => openFn(input));
    input.addEventListener('input', () => {
      syncComboHasValue(input);
      openFn(input);
    });
    input.addEventListener('keydown', (e) => {
      if (!state.dropdown.open || state.dropdown.owner !== input.closest('.combo-wrap')) {
        if (e.key === 'ArrowDown') {
          e.preventDefault();
          openFn(input);
        }
        return;
      }
      handleDropdownKeydown(e);
    });
  }

  function handleDropdownKeydown(e) {
    const dd = state.dropdown;
    if (!dd.open) return;
    if (e.key === 'Escape') {
      e.preventDefault();
      closeDropdown();
      return;
    }
    if (e.key === 'ArrowDown') {
      e.preventDefault();
      if (dd.items.length > 0) {
        dd.activeIndex = (dd.activeIndex + 1) % dd.items.length;
        syncDropdownActiveHighlight();
      }
      return;
    }
    if (e.key === 'ArrowUp') {
      e.preventDefault();
      if (dd.items.length > 0) {
        dd.activeIndex = (dd.activeIndex - 1 + dd.items.length) % dd.items.length;
        syncDropdownActiveHighlight();
      }
      return;
    }
    if (e.key === 'Enter' && dd.activeIndex >= 0 && dd.items[dd.activeIndex]) {
      e.preventDefault();
      dd.onSelect && dd.onSelect(dd.items[dd.activeIndex]);
    }
  }

  // ---------- Event Wiring ----------

  function bindEvents() {
    // Sidebar nav
    document.querySelectorAll('.nav-item').forEach((btn) => {
      btn.addEventListener('click', () => switchTab(btn.dataset.tab));
    });

    $('btn-theme-toggle').addEventListener('click', toggleTheme);
    $('btn-refresh-all').addEventListener('click', async () => {
      await Promise.all([loadOverview(), loadUVOverview(true), loadOutdated(true)]);
      if (state.currentFolder?.dir) await loadFolder(state.currentFolder.dir, false);
      if (state.tab === 'available' && state.selectedTool) await loadRemoteVersions(state.selectedTool, true);
      if (state.uvPythonsLoaded) await loadUVPythons();
      showToast('已刷新全部状态', 'success');
    });

    const runIconRefresh = async (btn, fn) => {
      if (!btn || btn.disabled) return;
      btn.disabled = true;
      btn.classList.add('is-spinning');
      try {
        await fn();
      } finally {
        btn.disabled = false;
        btn.classList.remove('is-spinning');
      }
    };

    const joinSubDir = (base, child) => {
      if (!base) return '';
      const sep = base.includes('\\') ? '\\' : '/';
      const trimmed = base.replace(/[\\/]+$/, '');
      return `${trimmed}${sep}${child}`;
    };

    $('btn-sidebar-mise-clean').addEventListener('click', () => {
      if (!state.overview?.mise_available) {
        showToast('未检测到可用的 mise 命令', 'error');
        return;
      }
      const dirs = state.overview?.doctor?.dirs || {};
      const lines = [];
      if (dirs.data) {
        lines.push(`• 下载安装包目录：${joinSubDir(dirs.data, 'downloads')}`);
        lines.push(`• 安装临时残留：${joinSubDir(dirs.data, 'installs')} 下的临时/未完成文件`);
      }
      if (dirs.cache) {
        lines.push(`• mise 缓存目录：${dirs.cache} (mise cache clear)`);
      } else {
        lines.push('• mise 缓存目录 (mise cache clear)');
      }
      openConfirmModal({
        title: '清理 mise 安装包与残留',
        message: '将清理 mise 下载的安装包、安装临时残留与本地缓存，不会删除已安装的工具版本与配置。',
        detail: lines.join('\n'),
        okText: '立即清理',
        okClass: 'primary',
        onConfirm: () => {
          startAction('/api/actions/clean-downloads', {}, '正在清理 mise 安装包与残留...');
        }
      });
    });

    $('btn-sidebar-mise-refresh').addEventListener('click', (e) => {
      runIconRefresh(e.currentTarget, async () => {
        await Promise.all([loadOverview(), loadOutdated(true)]);
        if (state.currentFolder?.dir) await loadFolder(state.currentFolder.dir, false);
        if (state.tab === 'available' && state.selectedTool) await loadRemoteVersions(state.selectedTool, true);
        showToast('已刷新 mise 状态', 'success');
      });
    });

    $('btn-sidebar-uv-clean').addEventListener('click', () => {
      const info = state.uvOverview?.info || {};
      if (!info.available) {
        showToast('未检测到可用的 uv 命令', 'error');
        return;
      }
      const lines = [];
      const cacheSize = info.cache_size ? `（当前占用 ${info.cache_size}）` : '';
      if (info.cache_dir) {
        lines.push(`• 下载与构建缓存：${info.cache_dir}${cacheSize} (uv cache clean)`);
      } else {
        lines.push(`• uv 下载与构建缓存${cacheSize} (uv cache clean)`);
      }
      if (info.python_dir) {
        lines.push(`• Python 安装残留：${joinSubDir(info.python_dir, '.temp')} 及临时文件`);
      }
      if (info.tool_dir) {
        lines.push(`• 工具安装残留：${joinSubDir(info.tool_dir, '.temp')} 及临时文件`);
      }
      openConfirmModal({
        title: '清理 uv 安装包与残留',
        message: '将清理 uv 下载缓存与 Python / 工具安装临时残留，不会删除已安装的 Python 版本与全局工具。',
        detail: lines.join('\n'),
        okText: '立即清理',
        okClass: 'uv-primary',
        onConfirm: () => {
          startAction('/api/uv/clean-downloads', {}, '正在清理 uv 安装包与残留...');
        }
      });
    });

    $('btn-sidebar-uv-refresh').addEventListener('click', (e) => {
      runIconRefresh(e.currentTarget, async () => {
        await loadUVOverview(true);
        if (state.uvPythonsLoaded) await loadUVPythons();
        if (state.currentFolder?.exists) await loadUVFolder(state.currentFolder.dir);
        showToast('已刷新 uv 状态', 'success');
      });
    });

    // Folder pickers
    ['btn-sidebar-pick', 'btn-quick-pick-folder', 'btn-folder-pick', 'btn-empty-pick'].forEach((id) => {
      $(id).addEventListener('click', pickFolderAndOpen);
    });

    $('kpi-folder-card').addEventListener('click', () => {
      if (state.currentFolder?.exists) {
        switchTab('folder');
      } else {
        pickFolderAndOpen();
      }
    });

    $('btn-open-cwd').addEventListener('click', () => {
      if (state.workingDir) loadFolder(state.workingDir, true);
    });

    $('btn-folder-load').addEventListener('click', () => {
      loadFolder($('folder-path-input').value, true);
    });

    $('folder-path-input').addEventListener('keydown', (e) => {
      if (e.key === 'Enter') loadFolder($('folder-path-input').value, true);
    });

    $('btn-folder-refresh').addEventListener('click', async (e) => {
      if (!state.currentFolder?.dir) return;
      const btn = e.currentTarget;
      if (btn.disabled) return;
      btn.disabled = true;
      const prevText = btn.textContent;
      btn.textContent = '↻ 刷新中...';
      try {
        await Promise.all([
          loadOverview(),
          loadFolder(state.currentFolder.dir, false)
        ]);
        showToast('已刷新当前目录状态', 'success');
      } finally {
        btn.disabled = false;
        btn.textContent = prevText;
      }
    });

    $('btn-folder-explorer').addEventListener('click', async () => {
      const dir = state.currentFolder?.dir || $('folder-path-input').value.trim();
      if (!dir) {
        showToast('请先选择文件夹', 'error');
        return;
      }
      try {
        await api('/api/folders/open-explorer', { method: 'POST', body: { dir } });
      } catch (err) {
        showToast(err.message, 'error');
      }
    });

    const folderOpenCfgBtn = $('btn-folder-open-config');
    if (folderOpenCfgBtn) {
      folderOpenCfgBtn.addEventListener('click', async (e) => {
        const path = e.currentTarget.dataset.path || state.currentFolder?.local_config_path || '';
        if (!path) return;
        try {
          await api('/api/files/open', { method: 'POST', body: { path } });
        } catch (err) {
          showToast(err.message, 'error');
        }
      });
    }

    $('btn-folder-trust').addEventListener('click', () => {
      if (!state.currentFolder?.dir) return;
      startAction('/api/actions/trust', { dir: state.currentFolder.dir }, '正在信任目录...');
    });

    $('btn-folder-install-all').addEventListener('click', () => {
      if (!state.currentFolder?.dir) return;
      startAction('/api/actions/install', { dir: state.currentFolder.dir }, '正在安装目录缺失版本...');
    });

    // Custom comboboxes for Folder & uv forms (mise + uv)
    bindCombobox('folder-add-tool', (el) => openToolCombo(el));
    bindCombobox('folder-add-version', (el) => openVersionCombo(el, 'folder-add-tool'));
    bindCombobox('folder-uv-version', (el) => openUVPythonCombo(el));
    bindCombobox('uv-global-version', (el) => openUVPythonCombo(el));
    bindCombobox('uv-tool-install-python', (el) => openUVPythonCombo(el));
    $('uv-tool-install-name').addEventListener('input', (e) => syncComboHasValue(e.target));

    // Popover option clicks & outside-click / scroll dismissal
    $('dropdown-popover').addEventListener('mousedown', (e) => {
      // Prevent input blur before click finishes.
      e.preventDefault();
    });
    $('dropdown-popover').addEventListener('click', (e) => {
      const favBtn = e.target.closest('.js-toggle-fav-tool');
      if (favBtn) {
        e.stopPropagation();
        toggleFavoriteTool(favBtn.dataset.tool);
        return;
      }
      const optBtn = e.target.closest('.dropdown-option');
      if (optBtn) {
        const idx = Number(optBtn.dataset.ddIdx);
        const item = state.dropdown.items[idx];
        if (item && state.dropdown.onSelect) {
          state.dropdown.onSelect(item);
        }
        return;
      }
      if (e.target.closest('#dd-footer-action') && state.dropdown.footerAction?.run) {
        state.dropdown.footerAction.run();
      }
    });

    document.addEventListener('keydown', (e) => {
      if (!$('confirm-modal-backdrop').classList.contains('hidden')) {
        if (e.key === 'Escape') {
          e.preventDefault();
          closeConfirmModal();
        }
        return;
      }
      if (!$('prune-modal-backdrop').classList.contains('hidden')) {
        if (e.key === 'Escape') {
          e.preventDefault();
          closePruneModal();
        }
        return;
      }
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'o') {
        e.preventDefault();
        pickFolderAndOpen();
        return;
      }
      if (!state.dropdown.open) return;
      if (state.dropdown.owner?.classList.contains('cselect')) {
        handleDropdownKeydown(e);
      } else if (e.key === 'Escape') {
        closeDropdown();
      }
    });

    // Generic themed confirm modal controls
    $('btn-confirm-modal-close').addEventListener('click', closeConfirmModal);
    $('btn-confirm-cancel').addEventListener('click', closeConfirmModal);
    $('btn-confirm-ok').addEventListener('click', () => {
      const fn = confirmCallback;
      closeConfirmModal();
      if (fn) fn();
    });
    $('confirm-modal-backdrop').addEventListener('click', (e) => {
      if (e.target === $('confirm-modal-backdrop')) closeConfirmModal();
    });

    window.addEventListener('resize', () => {
      if (state.dropdown.open) closeDropdown();
    });
    document.querySelector('.content')?.addEventListener('scroll', () => {
      if (state.dropdown.open) closeDropdown();
    });

    // Folder add form submit
    $('btn-folder-add-apply').addEventListener('click', () => {
      closeDropdown();
      if (!state.currentFolder?.exists) {
        showToast('请先选择文件夹', 'error');
        return;
      }
      const tool = $('folder-add-tool').value.trim();
      const version = $('folder-add-version').value.trim() || 'latest';
      if (!tool) {
        showToast('请输入工具名', 'error');
        return;
      }
      startAction('/api/actions/use', {
        scope: 'folder',
        dir: state.currentFolder.dir,
        target_file: state.folderTargetFile,
        tool,
        version
      }, `正在写入并切换 ${tool}@${version}`);
      setComboValue($('folder-add-tool'), '');
      setComboValue($('folder-add-version'), '');
    });

    $('btn-folder-browse-remote').addEventListener('click', () => {
      const tool = $('folder-add-tool').value.trim() || state.selectedTool || 'node';
      switchTab('available');
      loadRemoteVersions(tool);
    });

    // Prune / Cache Clean -> unified two-step confirmation modal
    let pruneModalStep = 1;
    let dangerModalMode = 'mise-prune';

    function setPruneModalStep(step) {
      pruneModalStep = step;
      const dialog = $('prune-modal-dialog');
      const title = $('prune-modal-title');
      const badge = $('prune-modal-step-badge');
      const isStep2 = step === 2;

      dialog.classList.toggle('danger-mode', isStep2);
      title.classList.toggle('danger-text', isStep2);
      title.textContent = isStep2
        ? '高危操作二次确认'
        : (dangerModalMode === 'uv-cache-clean' ? '确认清空 uv 全部缓存' : '确认清理未使用版本');
      badge.className = isStep2 ? 'badge red' : 'badge muted';
      badge.textContent = isStep2 ? '第 2 步 / 共 2 步' : '第 1 步 / 共 2 步';

      $('prune-step-1').classList.toggle('hidden', isStep2);
      $('prune-footer-step-1').classList.toggle('hidden', isStep2);
      $('prune-step-2').classList.toggle('hidden', !isStep2);
      $('prune-footer-step-2').classList.toggle('hidden', !isStep2);

      if (isStep2) {
        const input = $('prune-confirm-input');
        input.value = '';
        $('btn-prune-execute').disabled = true;
        setTimeout(() => input.focus(), 20);
      }
    }

    function closePruneModal() {
      $('prune-modal-backdrop').classList.add('hidden');
      $('prune-confirm-input').value = '';
      $('btn-prune-execute').disabled = true;
    }

    function openPruneModal() {
      closeDropdown();
      dangerModalMode = 'mise-prune';
      const prunable = state.overview?.prunable_tools || [];
      const listEl = $('prune-preview-list');

      if (prunable.length === 0) {
        $('prune-step1-summary').textContent = '当前未检测到可删除的已安装工具版本；继续执行仅会清理 mise 跟踪记录中已失效的配置文件条目。';
        listEl.innerHTML = `<div class="empty-hint small">暂无待删除的已安装工具版本</div>`;
        $('prune-step2-warning-detail').textContent =
          '即将执行 mise prune --yes，清理失效的配置文件跟踪记录并移除任何未被引用的版本文件，操作不可撤销。';
      } else {
        $('prune-step1-summary').textContent = `以下共 ${prunable.length} 个未使用的已安装版本将被清理删除：`;
        listEl.innerHTML = prunable.map((item) => `
          <div class="prune-preview-item">
            <div class="prune-preview-spec">
              <span>${esc(item.tool)}@${esc(item.version)}</span>
              <span class="badge amber">将被删除</span>
            </div>
            <div class="prune-preview-path selectable">${esc(item.install_path || '')}</div>
          </div>`).join('');

        const specs = prunable.map((item) => `${item.tool}@${item.version}`).join('、');
        $('prune-step2-warning-detail').textContent =
          `本次操作将永久删除以下 ${prunable.length} 个已安装版本：${specs}。如果仍有未纳入 mise 跟踪的脚本、终端或 IDE 正在直接引用上述安装目录，清理后将立即失效且无法恢复！`;
      }

      setPruneModalStep(1);
      $('prune-modal-backdrop').classList.remove('hidden');
    }

    function openUVCacheCleanModal() {
      closeDropdown();
      dangerModalMode = 'uv-cache-clean';
      const info = state.uvOverview?.info || {};
      const cacheDir = info.cache_dir || 'uv 默认缓存目录';
      const cacheSize = info.cache_size || '未知大小';
      $('prune-step1-summary').textContent = `即将清空 uv 全部下载与构建缓存（当前占用：${cacheSize}）：`;
      $('prune-preview-list').innerHTML = `
        <div class="prune-preview-item">
          <div class="prune-preview-spec">
            <span>uv cache clean</span>
            <span class="badge amber">${esc(cacheSize)}</span>
          </div>
          <div class="prune-preview-path selectable">${esc(cacheDir)}</div>
        </div>`;
      $('prune-step2-warning-detail').textContent =
        `将永久清空 ${cacheDir} 下的全部 wheel、sdist 与虚拟环境缓存（${cacheSize}），后续首次安装依赖将重新从网络下载并构建，操作无法撤销！`;
      setPruneModalStep(1);
      $('prune-modal-backdrop').classList.remove('hidden');
    }

    function submitPruneExecute() {
      if (pruneModalStep !== 2) return;
      const val = $('prune-confirm-input').value.trim();
      if (val !== 'clean all') return;
      closePruneModal();
      if (dangerModalMode === 'uv-cache-clean') {
        startAction('/api/uv/cache/clean', { confirm: 'clean all' }, '正在清空 uv 全部缓存...');
      } else {
        startAction('/api/actions/prune', { confirm: 'clean all' }, '正在清理未使用的已安装版本...');
      }
    }

    $('btn-overview-prune').addEventListener('click', openPruneModal);
    $('btn-installed-prune').addEventListener('click', openPruneModal);
    $('btn-uv-cache-clean').addEventListener('click', openUVCacheCleanModal);
    $('btn-uv-cache-prune').addEventListener('click', () => {
      startAction('/api/uv/cache/prune', {}, '正在清理 uv 悬空缓存...');
    });
    const refreshUVAll = async () => {
      await loadUVOverview(true);
      if (state.uvPythonsLoaded) await loadUVPythons();
      if (state.currentFolder?.exists) await loadUVFolder(state.currentFolder.dir);
      showToast('已刷新 uv 状态', 'success');
    };
    $('btn-uv-refresh').addEventListener('click', refreshUVAll);
    $('btn-uv-installed-refresh').addEventListener('click', refreshUVAll);
    $('btn-uv-available-refresh').addEventListener('click', async () => {
      await loadUVPythons();
      showToast('已刷新可安装 Python 列表', 'success');
    });
    $('uv-installed-search').addEventListener('input', renderUVInstalledGrid);
    $('btn-uv-tools-refresh').addEventListener('click', async () => {
      await loadUVOverview(true);
      showToast('已刷新 uv 工具列表', 'success');
    });
    $('btn-uv-tools-upgrade-all').addEventListener('click', () => {
      startAction('/api/uv/tool/upgrade', { all: true }, '正在升级全部 uv 全局工具...');
    });

    // uv catalog filters
    document.querySelectorAll('#uv-impl-pills .pill-btn').forEach((btn) => {
      btn.addEventListener('click', () => {
        state.uvImplFilter = btn.dataset.impl;
        document.querySelectorAll('#uv-impl-pills .pill-btn').forEach((b) => b.classList.toggle('active', b === btn));
        renderUVAvailablePythons();
      });
    });
    $('uv-python-search').addEventListener('input', renderUVAvailablePythons);
    $('uv-opt-prerelease').addEventListener('change', renderUVAvailablePythons);
    $('uv-opt-freethreaded').addEventListener('change', renderUVAvailablePythons);
    $('uv-opt-all-versions').addEventListener('change', loadUVPythons);

    // uv global pin controls
    $('btn-uv-global-pin').addEventListener('click', () => {
      closeDropdown();
      const ver = $('uv-global-version').value.trim();
      if (!ver) {
        showToast('请输入或选择 Python 版本', 'error');
        return;
      }
      startAction('/api/uv/python/pin', { scope: 'global', version: ver }, `正在设置 uv 全局 Python ${ver}`);
      setComboValue($('uv-global-version'), '');
    });
    $('btn-uv-global-unpin').addEventListener('click', () => {
      startAction('/api/uv/python/pin', { scope: 'global', remove: true }, '正在移除 uv 全局 Python Pin');
    });

    // uv folder pin & venv controls (in 文件夹版本 view)
    $('btn-folder-uv-pin').addEventListener('click', () => {
      closeDropdown();
      if (!state.currentFolder?.exists) {
        showToast('请先选择项目文件夹', 'error');
        return;
      }
      const ver = $('folder-uv-version').value.trim();
      if (!ver) {
        showToast('请输入或选择 Python 版本', 'error');
        return;
      }
      startAction('/api/uv/python/pin', { scope: 'folder', dir: state.currentFolder.dir, version: ver }, `正在写入目录 .python-version (${ver})`);
    });
    $('btn-folder-uv-venv').addEventListener('click', () => {
      closeDropdown();
      if (!state.currentFolder?.exists) {
        showToast('请先选择项目文件夹', 'error');
        return;
      }
      const ver = $('folder-uv-version').value.trim();
      startAction('/api/uv/venv', { dir: state.currentFolder.dir, version: ver }, '正在使用 uv 创建 .venv 虚拟环境...');
    });
    $('btn-folder-uv-unpin').addEventListener('click', () => {
      if (!state.currentFolder?.exists) return;
      startAction('/api/uv/python/pin', { scope: 'folder', dir: state.currentFolder.dir, remove: true }, '正在移除目录 .python-version');
    });

    // uv tool install bar
    $('btn-uv-tool-install').addEventListener('click', () => {
      closeDropdown();
      const name = $('uv-tool-install-name').value.trim();
      const python = $('uv-tool-install-python').value.trim();
      if (!name) {
        showToast('请输入要安装的 PyPI 工具包名', 'error');
        return;
      }
      startAction('/api/uv/tool/install', { name, python }, `正在安装 uv 全局工具：${name}`);
      setComboValue($('uv-tool-install-name'), '');
      setComboValue($('uv-tool-install-python'), '');
    });
    $('uv-tool-install-name').addEventListener('keydown', (e) => {
      if (e.key === 'Enter') $('btn-uv-tool-install').click();
    });
    $('btn-prune-modal-close').addEventListener('click', closePruneModal);
    $('btn-prune-cancel-1').addEventListener('click', closePruneModal);
    $('btn-prune-cancel-2').addEventListener('click', closePruneModal);
    $('btn-prune-next').addEventListener('click', () => setPruneModalStep(2));
    $('btn-prune-back').addEventListener('click', () => setPruneModalStep(1));
    $('btn-prune-execute').addEventListener('click', submitPruneExecute);
    $('prune-modal-backdrop').addEventListener('click', (e) => {
      if (e.target === $('prune-modal-backdrop')) closePruneModal();
    });
    $('prune-confirm-input').addEventListener('input', (e) => {
      $('btn-prune-execute').disabled = e.target.value.trim() !== 'clean all';
    });
    $('prune-confirm-input').addEventListener('keydown', (e) => {
      if (e.key === 'Enter' && !$('btn-prune-execute').disabled) {
        e.preventDefault();
        submitPruneExecute();
      }
    });

    // Installed filter
    $('installed-search').addEventListener('input', renderInstalled);

    // Registry search & remote filters
    $('registry-search').addEventListener('input', (e) => {
      clearTimeout(state.registryDebounce);
      const val = e.target.value;
      state.registryDebounce = setTimeout(() => loadRegistry(val), 180);
    });

    $('registry-search').addEventListener('keydown', (e) => {
      if (e.key === 'Enter') {
        const val = e.target.value.trim();
        if (val) loadRemoteVersions(val);
      }
    });

    $('remote-version-filter').addEventListener('input', () => {
      state.remoteLimit = 120;
      renderRemoteVersions();
    });

    $('remote-prerelease').addEventListener('change', () => {
      loadRemoteVersions(state.selectedTool);
    });

    $('btn-remote-refresh').addEventListener('click', () => {
      loadRemoteVersions(state.selectedTool, true);
    });

    // Drawer controls
    $('btn-toggle-drawer').addEventListener('click', () => openDrawer());
    $('drawer-header-bar').addEventListener('click', (e) => {
      if (e.target.closest('button')) return;
      openDrawer();
    });
    $('btn-collapse-drawer').addEventListener('click', () => openDrawer());
    $('btn-clear-tasks').addEventListener('click', async () => {
      try {
        const res = await api('/api/tasks/clear', { method: 'POST' });
        state.tasks = res.tasks || [];
        if (typeof res.revision === 'number') state.tasksRevision = res.revision;
        renderTasks();
      } catch (err) {
        showToast(err.message, 'error');
      }
    });

    // Delegated clicks across dynamic tables/lists
    document.addEventListener('click', async (e) => {
      // Custom combobox clear (×) button
      const comboClear = e.target.closest('.combo-clear');
      if (comboClear) {
        e.stopPropagation();
        const targetId = comboClear.dataset.clearFor;
        const inputEl = $(targetId);
        if (inputEl) {
          setComboValue(inputEl, '');
          inputEl.focus();
          openComboById(targetId);
        }
        return;
      }

      // Custom combobox chevron toggle
      const comboToggle = e.target.closest('.combo-toggle');
      if (comboToggle) {
        e.stopPropagation();
        const targetId = comboToggle.dataset.comboFor;
        const inputEl = $(targetId);
        const wrap = comboToggle.closest('.combo-wrap');
        if (state.dropdown.open && state.dropdown.owner === wrap) {
          closeDropdown();
          return;
        }
        if (inputEl) {
          inputEl.focus();
          openComboById(targetId);
        }
        return;
      }

      // Star favorite button in catalog list (outside popover)
      const catalogFav = e.target.closest('.catalog-item .js-toggle-fav-tool');
      if (catalogFav) {
        e.stopPropagation();
        toggleFavoriteTool(catalogFav.dataset.tool);
        return;
      }

      // Custom select triggers (target file & row version switchers)
      const cselectTrigger = e.target.closest('.cselect-trigger');
      if (cselectTrigger) {
        e.stopPropagation();
        const cselect = cselectTrigger.closest('.cselect');
        if (state.dropdown.open && state.dropdown.owner === cselect) {
          closeDropdown();
          return;
        }
        if (cselect.id === 'folder-target-file-cselect') {
          openTargetFileSelect(cselect);
        } else if (cselect.classList.contains('js-version-cselect')) {
          openRowVersionSelect(cselect);
        }
        return;
      }

      // Close dropdown when clicking anywhere outside its owner and popover
      if (state.dropdown.open &&
          !e.target.closest('#dropdown-popover') &&
          !(state.dropdown.owner && state.dropdown.owner.contains(e.target))) {
        closeDropdown();
      }

      const pinBtn = e.target.closest('.js-pin-folder');
      if (pinBtn) {
        e.stopPropagation();
        const res = await api('/api/folders/pin', { method: 'POST', body: { dir: pinBtn.dataset.dir } });
        state.appState = res.state;
        renderRecentFolders();
        return;
      }

      const remBtn = e.target.closest('.js-remove-folder');
      if (remBtn) {
        e.stopPropagation();
        const res = await api('/api/folders/remove', { method: 'POST', body: { dir: remBtn.dataset.dir } });
        state.appState = res.state;
        renderRecentFolders();
        return;
      }

      const recentItem = e.target.closest('.recent-item');
      if (recentItem) {
        await loadFolder(recentItem.dataset.dir, true);
        switchTab('folder');
        return;
      }

      const folderChip = e.target.closest('.js-folder-chip');
      if (folderChip) {
        setComboValue($('folder-add-tool'), folderChip.dataset.tool);
        $('folder-add-version').focus();
        return;
      }

      const popChip = e.target.closest('#popular-tools-chips .chip');
      if (popChip) {
        loadRemoteVersions(popChip.dataset.tool);
        return;
      }

      const pickTool = e.target.closest('.js-pick-tool');
      if (pickTool) {
        loadRemoteVersions(pickTool.dataset.tool);
        return;
      }

      const switchTabBtn = e.target.closest('.js-switch-tab');
      if (switchTabBtn && switchTabBtn.dataset.tab) {
        switchTab(switchTabBtn.dataset.tab);
        return;
      }

      const jumpRemote = e.target.closest('.js-jump-remote');
      if (jumpRemote) {
        switchTab('available');
        loadRemoteVersions(jumpRemote.dataset.tool);
        return;
      }

      const globalSwitch = e.target.closest('.js-global-switch');
      if (globalSwitch) {
        closeDropdown();
        const tool = globalSwitch.dataset.tool;
        const cselect = globalSwitch.parentElement.querySelector('.js-version-cselect');
        const version = cselect ? cselect.dataset.value : '';
        if (version) {
          startAction('/api/actions/use', { scope: 'global', tool, version }, `正在切换全局 ${tool}@${version}`);
        }
        return;
      }

      const globalUnuse = e.target.closest('.js-global-unuse');
      if (globalUnuse) {
        const tool = globalUnuse.dataset.tool;
        startAction('/api/actions/unuse', { scope: 'global', tool, prune: false }, `正在移除全局配置 ${tool}`);
        return;
      }

      const globalUpgrade = e.target.closest('.js-upgrade-global');
      if (globalUpgrade) {
        const tool = globalUpgrade.dataset.tool;
        const version = globalUpgrade.dataset.ver;
        if (tool && version) {
          startAction('/api/actions/use', { scope: 'global', tool, version }, `正在升级全局 ${tool}@${version}`);
        }
        return;
      }

      const folderSwitch = e.target.closest('.js-folder-switch');
      if (folderSwitch) {
        closeDropdown();
        const tool = folderSwitch.dataset.tool;
        const cselect = folderSwitch.parentElement.querySelector('.js-version-cselect');
        const version = cselect ? cselect.dataset.value : '';
        if (version && state.currentFolder?.exists) {
          startAction('/api/actions/use', {
            scope: 'folder',
            dir: state.currentFolder.dir,
            target_file: state.folderTargetFile,
            tool,
            version
          }, `正在切换目录 ${tool}@${version}`);
        }
        return;
      }

      const folderUnuse = e.target.closest('.js-folder-unuse');
      if (folderUnuse) {
        if (!state.currentFolder?.exists) return;
        startAction('/api/actions/unuse', {
          scope: 'folder',
          dir: state.currentFolder.dir,
          target_file: folderUnuse.dataset.source || '',
          tool: folderUnuse.dataset.tool,
          prune: false
        }, `正在移出目录配置 ${folderUnuse.dataset.tool}`);
        return;
      }

      const installOne = e.target.closest('.js-install-one');
      if (installOne) {
        const tool = installOne.dataset.tool;
        const version = installOne.dataset.ver;
        startAction('/api/actions/install', { tool, version }, `开始安装 ${tool}@${version}`);
        return;
      }

      const setGlobal = e.target.closest('.js-set-global');
      if (setGlobal) {
        const tool = setGlobal.dataset.tool;
        const version = setGlobal.dataset.ver;
        startAction('/api/actions/use', { scope: 'global', tool, version }, `正在设置全局默认 ${tool}@${version}`);
        return;
      }

      const setFolder = e.target.closest('.js-set-folder');
      if (setFolder) {
        if (!state.currentFolder?.exists) {
          showToast('请先在「文件夹版本」中选择目录', 'error');
          return;
        }
        const tool = setFolder.dataset.tool;
        const version = setFolder.dataset.ver;
        startAction('/api/actions/use', {
          scope: 'folder',
          dir: state.currentFolder.dir,
          target_file: state.folderTargetFile,
          tool,
          version
        }, `正在切换到当前目录 ${tool}@${version}`);
        return;
      }

      const uninstallOne = e.target.closest('.js-uninstall-one');
      if (uninstallOne) {
        const tool = uninstallOne.dataset.tool;
        const version = uninstallOne.dataset.ver;
        openConfirmModal({
          title: '确认卸载版本',
          message: `确定要卸载 ${tool}@${version} 吗？`,
          detail: '将执行 mise uninstall 删除该已安装版本文件，但不会修改配置文件。',
          okText: '确认卸载',
          onConfirm: () => startAction('/api/actions/uninstall', { tool, version }, `正在卸载 ${tool}@${version}`)
        });
        return;
      }

      if (e.target.id === 'btn-remote-load-more') {
        state.remoteLimit += 200;
        renderRemoteVersions();
        return;
      }

      const copyBtn = e.target.closest('.js-copy-text');
      if (copyBtn) {
        copyText(copyBtn.dataset.copy);
        return;
      }

      // uv delegated actions
      const openDirBtn = e.target.closest('.js-open-dir');
      if (openDirBtn) {
        try {
          await api('/api/folders/open-explorer', { method: 'POST', body: { dir: openDirBtn.dataset.dir } });
        } catch (err) {
          showToast(err.message, 'error');
        }
        return;
      }

      const openFileBtn = e.target.closest('.js-open-file');
      if (openFileBtn) {
        try {
          await api('/api/files/open', { method: 'POST', body: { path: openFileBtn.dataset.path } });
        } catch (err) {
          showToast(err.message, 'error');
        }
        return;
      }

      const cancelTaskBtn = e.target.closest('.js-cancel-task');
      if (cancelTaskBtn) {
        const id = cancelTaskBtn.dataset.id;
        if (id) {
          cancelTaskBtn.disabled = true;
          try {
            await api('/api/tasks/cancel', { method: 'POST', body: { id } });
            showToast('正在取消任务...', 'info');
            await pollTasks(true);
          } catch (err) {
            cancelTaskBtn.disabled = false;
            showToast(err.message, 'error');
          }
        }
        return;
      }

      const uvPinGlobal = e.target.closest('.js-uv-pin-global');
      if (uvPinGlobal) {
        const ver = uvPinGlobal.dataset.ver;
        startAction('/api/uv/python/pin', { scope: 'global', version: ver }, `正在切换 uv 全局 Python ${ver}`);
        return;
      }

      const uvPinFolder = e.target.closest('.js-uv-pin-folder');
      if (uvPinFolder) {
        if (!state.currentFolder?.exists) {
          showToast('请先选择项目文件夹', 'error');
          return;
        }
        const ver = uvPinFolder.dataset.ver;
        startAction('/api/uv/python/pin', { scope: 'folder', dir: state.currentFolder.dir, version: ver }, `正在切换目录 Python ${ver}`);
        return;
      }

      const uvPyUninstall = e.target.closest('.js-uv-py-uninstall');
      if (uvPyUninstall) {
        const key = uvPyUninstall.dataset.key || uvPyUninstall.dataset.ver;
        const ver = uvPyUninstall.dataset.ver;
        openConfirmModal({
          title: '确认卸载 Python',
          message: `确定要卸载 uv 管理的 Python ${ver} 吗？`,
          detail: `目标解释器标识：${key}`,
          okText: '确认卸载',
          onConfirm: () => startAction('/api/uv/python/uninstall', { version: key }, `正在卸载 Python ${ver}`)
        });
        return;
      }

      const uvPyInstall = e.target.closest('.js-uv-py-install');
      if (uvPyInstall) {
        const ver = uvPyInstall.dataset.ver;
        startAction('/api/uv/python/install', { version: ver }, `正在安装 Python ${ver}`);
        return;
      }

      const uvPyInstallDefault = e.target.closest('.js-uv-py-install-default');
      if (uvPyInstallDefault) {
        const ver = uvPyInstallDefault.dataset.ver;
        startAction('/api/uv/python/install', { version: ver, default: true }, `正在安装并设为全局默认 Python ${ver}`);
        return;
      }

      const uvPyInstallFolder = e.target.closest('.js-uv-py-install-folder');
      if (uvPyInstallFolder) {
        if (!state.currentFolder?.exists) {
          showToast('请先选择项目文件夹', 'error');
          return;
        }
        const ver = uvPyInstallFolder.dataset.ver;
        startAction('/api/uv/python/install', { version: ver, pin_dir: state.currentFolder.dir }, `正在安装并应用 Python ${ver} 到当前目录`);
        return;
      }

      const uvToolQuickInstall = e.target.closest('.js-uv-tool-quick-install');
      if (uvToolQuickInstall) {
        const name = uvToolQuickInstall.dataset.name;
        startAction('/api/uv/tool/install', { name }, `正在安装 uv 全局工具：${name}`);
        return;
      }

      const uvToolUpgrade = e.target.closest('.js-uv-tool-upgrade');
      if (uvToolUpgrade) {
        const name = uvToolUpgrade.dataset.name;
        startAction('/api/uv/tool/upgrade', { name }, `正在升级 uv 工具：${name}`);
        return;
      }

      const uvToolUninstall = e.target.closest('.js-uv-tool-uninstall');
      if (uvToolUninstall) {
        const name = uvToolUninstall.dataset.name;
        openConfirmModal({
          title: '确认卸载 uv 工具',
          message: `确定要卸载 uv 全局工具 ${name} 吗？`,
          detail: '将执行 uv tool uninstall 移除该工具及其独立虚拟环境。',
          okText: '确认卸载',
          onConfirm: () => startAction('/api/uv/tool/uninstall', { name }, `正在卸载 uv 工具：${name}`)
        });
      }
    });
  }

  // ---------- Bootstrap ----------

  async function init() {
    initTheme();
    renderFavoriteChips();
    bindEvents();
    await Promise.all([loadOverview(), loadUVOverview(), loadAppState(), pollTasks()]);
  }

  document.addEventListener('DOMContentLoaded', init);
})();
