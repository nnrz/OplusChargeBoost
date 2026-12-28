import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import vm from 'node:vm';
import { fileURLToPath } from 'node:url';

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const webroot = path.join(root, '产物', 'cvchg', 'webroot');
const appPath = path.join(webroot, 'app.js');
const htmlPath = path.join(webroot, 'index.html');

class ClassList {
  constructor(el) { this.el = el; }
  _set() { return this.el._classes; }
  add(...names) { for (const n of names) this._set().add(n); }
  remove(...names) { for (const n of names) this._set().delete(n); }
  contains(name) { return this._set().has(name); }
  toggle(name, force) {
    if (force === undefined) {
      if (this._set().has(name)) { this._set().delete(name); return false; }
      this._set().add(name); return true;
    }
    if (force) this._set().add(name); else this._set().delete(name);
    return !!force;
  }
}

class FakeElement {
  constructor(tag = 'div', id = '') {
    this.tagName = String(tag).toUpperCase();
    this.id = id;
    this._classes = new Set();
    this._attrs = Object.create(null);
    this.style = { setProperty(k, v) { this[k] = v; } };
    this.children = [];
    this.textContent = '';
    this.value = '';
    this.min = '';
    this.max = '';
    this.hidden = false;
    this.disabled = false;
    this.title = '';
    this.offsetWidth = 0;
    this.offsetHeight = 0;
    this.tabIndex = 0;
    this.classList = new ClassList(this);
  }
  get className() { return [...this._classes].join(' '); }
  set className(v) { this._classes = new Set(String(v || '').split(/\s+/).filter(Boolean)); }
  appendChild(child) { this.children.push(child); return child; }
  replaceChildren(...nodes) { this.children = nodes.slice(); }
  querySelector() { return null; }
  querySelectorAll() { return []; }
  contains() { return false; }
  addEventListener() {}
  removeEventListener() {}
  setAttribute(k, v) { this._attrs[k] = String(v); }
  getAttribute(k) { return Object.prototype.hasOwnProperty.call(this._attrs, k) ? this._attrs[k] : null; }
  focus() {}
  blur() {}
  closest() { return null; }
  getBoundingClientRect() { return { left: 0, top: 0, width: 0, height: 0, right: 0, bottom: 0 }; }
}

function textOf(node) {
  if (!node) return '';
  let out = typeof node.textContent === 'string' ? node.textContent : '';
  if (Array.isArray(node.children) && node.children.length) {
    out += (out ? ' ' : '') + node.children.map(textOf).join(' ');
  }
  return out;
}

const html = fs.readFileSync(htmlPath, 'utf8');
const ids = [...html.matchAll(/\bid="([^"]+)"/g)].map((m) => m[1]);
const elements = new Map();
for (const id of ids) elements.set(id, new FakeElement('div', id));

const document = {
  body: new FakeElement('body', 'body'),
  documentElement: new FakeElement('html', 'html'),
  activeElement: null,
  hidden: false,
  getElementById(id) {
    if (!elements.has(id)) elements.set(id, new FakeElement('div', id));
    return elements.get(id);
  },
  createElement(tag) { return new FakeElement(tag); },
  createDocumentFragment() { return new FakeElement('fragment'); },
  createTextNode(text) { return { textContent: String(text) }; },
  querySelectorAll() { return []; },
  querySelector() { return null; },
  addEventListener() {},
  removeEventListener() {},
};

let execCalls = 0;
const sandbox = {
  console,
  document,
  navigator: { clipboard: { writeText: async () => {} } },
  localStorage: { getItem: () => null, setItem: () => {} },
  setTimeout: () => 0,
  clearTimeout: () => {},
  setInterval: () => 0,
  clearInterval: () => {},
  requestAnimationFrame: () => 0,
  matchMedia: () => ({ matches: false, addEventListener() {}, addListener() {} }),
  ksu: {
    moduleInfo: () => ({ moduleDir: '/data/adb/modules/cvchg' }),
    exec: () => { execCalls++; return new Promise(() => {}); },
  },
};
sandbox.window = sandbox;
sandbox.globalThis = sandbox;
sandbox.__cvchgTestMode = true;

const original = fs.readFileSync(appPath, 'utf8');
const marker = '  initTheme();\n';
const at = original.indexOf(marker);
assert.ok(at > 0, 'initTheme marker not found');
const injected = [
  '  if (window.__cvchgTestMode) {',
  '    window.__cvchgTest = { isA17, parseA17Stat, parseA17FullStat, renderStatus, liveProtoName, PHASE_MAP, state, loadNodes, applyConfPairs, renderNotices };',
  '    return;',
  '  }',
  '  initTheme();',
].join('\n');
const testSource = original.slice(0, at) + injected + original.slice(at + marker.length);
vm.runInNewContext(testSource, sandbox, { filename: appPath });
const t = sandbox.__cvchgTest;
assert.ok(t, 'test hook missing');
const el = (id) => document.getElementById(id);
const txt = (id) => textOf(el(id));

function makeA17(overrides = {}) {
  return {
    RESULT: 'ok', PLATFORM_ROUTE: 'a17-svooc-cap-only', CTL_PHASE: 'a17_direct',
    HT_HOLD: '0', HOOK_LOADED: '1', A17_DIRECT_READY: '1', A17_STAT: '1 188 108',
    A17_FULL_GUARD: '0', A17_FULL_STAT: '1 0 0 0 0',
    SVC_PID: '4321', SVOOC_IBUS_MA: '5000', CFG_SVOOC_CAP_MAX: '5000',
    CFG_VOOC_ENABLE: '1', CFG_SVOOC_CV_ENABLE: '1', CFG_UFCS_ENABLE: '1', CFG_PPS_ENABLE: '1',
    CFG_ENGAGE_MAX_TEMP: '495', CFG_ENGAGE_RESUME_TEMP: '475', CFG_CELL_SERIES: '0',
    WIRED_ONLINE: '1', CHARGE_TYPE: '14', VBAT_MV: '4000', IBAT_MA: '-1500', PACK_MW: '6000',
    UI_SOC: '50', BATT_SOC: '50', BATT_TEMP: '350', SHELL_TEMP: '330', VBUS_MV: '9000', ADAPTER_POWER: '90000',
    POLICY_ENGAGE_MAX_TEMP: '495', POLICY_WARM_TARGET: '495', POLICY_FV_DEFAULT: '4560',
    POLICY_PPS_CLAMP_MV: '4480', POLICY_UFCS_CAP_MAX: '9100',
    ...overrides,
  };
}

// Pure helper and parser coverage.
assert.equal(t.isA17({ PLATFORM_ROUTE: 'a17-svooc-cap-only' }), true);
assert.equal(t.isA17({ PLATFORM_ROUTE: 'voter' }), false);
assert.equal(t.isA17(null), false);
assert.equal(JSON.stringify(t.parseA17Stat({ A17_STAT: '1 188 108' })), JSON.stringify({ valid: true, ok: true, seen: 188, capped: 108 }));
assert.equal(JSON.stringify(t.parseA17Stat({ A17_STAT: '0 0 0' })), JSON.stringify({ valid: true, ok: false, seen: 0, capped: 0 }));
for (const bad of ['', '1', '1 2', '2 1 2', '1 -1 2', '1 2.5 3', '1 2 3 4', '1 x 3']) {
  assert.equal(t.parseA17Stat({ A17_STAT: bad }).valid, false, 'invalid stat accepted: ' + bad);
}
assert.equal(t.PHASE_MAP.a17_direct.text, 'SVOOC 直连限流');
assert.equal(t.PHASE_MAP.a17_hold.cls, 'warn');
assert.equal(t.liveProtoName(makeA17({ CHARGE_TYPE: '5' })), 'SVOOC (直连上限)');
assert.equal(JSON.stringify(t.parseA17FullStat({ A17_FULL_STAT: '1 12 4 8 1' })), JSON.stringify({ valid: true, ok: true, seen: 12, suppressed: 4, passed: 8, armed: true }));
for (const bad of ['', '1 2 3 4', '2 2 3 4 1', '1 2 3 4 2', '1 -1 3 4 1', '1 2 3 4 1 9']) {
  assert.equal(t.parseA17FullStat({ A17_FULL_STAT: bad }).valid, false, 'invalid full stat accepted: ' + bad);
}

// Active A17 cap-only route.
t.renderStatus(makeA17());
assert.equal(document.body.classList.contains('a17-direct'), true);
assert.equal(txt('phaseText'), 'SVOOC 直连限流');
assert.equal(txt('hookVal'), 'SVOOC 直连上限 5000 mA');
assert.equal(txt('a17CapVal'), '5000');
assert.equal(txt('a17ReadyText'), '已注册');
assert.equal(txt('a17SeenVal'), '188');
assert.equal(txt('a17CappedVal'), '108');
assert.equal(el('voocSwitch').disabled, false);
assert.match(txt('voocDesc'), /Android 17 直连模式/);
assert.match(txt('svcSummary'), /直连守护运行中/);
assert.match(txt('diagDeviceSub'), /Android 17 直连限流/);
assert.match(txt('a17DiagService'), /直连守护 #4321/);
assert.match(txt('a17DiagHook'), /已注册/);
assert.match(txt('a17DiagCap'), /5000 mA/);
assert.match(txt('a17DiagStats'), /触发 188 次/);
assert.match(txt('a17DiagTemp'), /温控门控正常/);
assert.match(txt('a17DiagGuard'), /默认关闭/);
assert.match(txt('notices'), /仅限制 SVOOC 请求电流上限/);
assert.match(txt('notices'), /低电流满充保护默认关闭/);
assert.doesNotMatch(txt('notices'), /满充判定拦截未开启/);

// Low-current full guard requested/armed/not-armed/unavailable states.
t.renderStatus(makeA17({ A17_FULL_GUARD: '1', A17_FULL_STAT: '1 12 4 8 1' }));
assert.match(txt('a17DiagGuard'), /租约有效/);
assert.match(txt('a17DiagGuard'), /拦截 4/);
assert.match(txt('notices'), /低电流满充保护租约有效/);
t.renderStatus(makeA17({ A17_FULL_GUARD: '1', A17_FULL_STAT: '1 12 4 8 0' }));
assert.match(txt('a17DiagGuard'), /租约未激活/);
assert.match(txt('notices'), /租约未激活/);
t.renderStatus(makeA17({ A17_FULL_GUARD: '1', A17_FULL_STAT: '0 0 0 0 0' }));
assert.match(txt('a17DiagGuard'), /不可用/);
assert.match(txt('notices'), /当前不可用/);

// High-temperature release.
t.renderStatus(makeA17({ CTL_PHASE: 'a17_hold', HT_HOLD: '1' }));
assert.equal(txt('phaseText'), '高温释放 · 交还原厂');
assert.equal(txt('hookVal'), '高温释放 · 已交还原厂');
assert.match(txt('notices'), /高温退回原厂状态/);
assert.match(txt('a17DiagTemp'), /高温释放中/);

// Not-ready and disabled states.
t.renderStatus(makeA17({ A17_DIRECT_READY: '0', A17_STAT: '0 0 0' }));
assert.equal(txt('hookVal'), '直连钩子未就绪');
assert.match(txt('notices'), /直连钩子未就绪/);
t.renderStatus(makeA17({ CFG_VOOC_ENABLE: '0' }));
assert.equal(txt('hookVal'), 'SVOOC 上限已停用');
assert.match(txt('notices'), /当前已停用/);
t.renderStatus(makeA17({ SVOOC_IBUS_MA: '0' }));
assert.equal(txt('hookVal'), '直连待机（未施加封顶）');
assert.match(txt('notices'), /当前待机/);
t.renderStatus(makeA17({ SVC_PID: '0' }));
assert.match(txt('svcSummary'), /未运行/);
assert.match(txt('notices'), /守护服务未运行/);

// Legacy voter route must not receive A17 body class or A17 overview text.
t.renderStatus(makeA17({
  PLATFORM_ROUTE: 'voter', CTL_PHASE: 'engaged', SVC_PID: '99', ZW_PID: '88', CW_PID: '0',
  CAPS_AP_VOOCPHY: '1', CAPS_VOOC_DISABLE: '1', CAPS_UFCS_DISABLE: '1', CAPS_PPS_DISABLE: '1',
  VOOC_DIS_ACTIVE: '0', VOOC_DIS_VAL: '0', CFG_FULL_HOOK_ENABLE: '1', FULL_HOOK: '1',
  FULL_STAT: '10 2 1', WARM_STAT: '1 1 0 4500 1 1 0 4500 1 1 0 495 495',
  PUC_STAT: '0 0 1 0 0 0 0 0', PDO_STAT: '1 0 0 0 0 0 0 0 0', TFG_STAT: '1 350 1',
  DYN_CAP: '5000', DYN_CEILING: '6000', LAST_TARGET_MA: '5000', TIMER_COUNT: '0',
  CAPS_SHELL_INJECT: '0', CAPS_PLC_BUCK: '0',
}));
assert.equal(document.body.classList.contains('a17-direct'), false);
assert.equal(txt('phaseText'), '模块接管');
assert.doesNotMatch(txt('hookVal'), /直连上限/);

// A17 node load must be skipped without invoking the backend.
t.state.status = makeA17();
const callsBefore = execCalls;
assert.equal(await t.loadNodes(), true);
assert.equal(execCalls, callsBefore);

console.log('webui A17 regression: PASS');
