// Postman `pm.*` subset for DevHub. Runs inside QuickJS with no fs, no network, no timers.
// Input comes in as the JSON string `__input`; the result is read back from `__out`.
(function () {
  'use strict';
  const I = JSON.parse(globalThis.__input);
  delete globalThis.__input;
  // Language of DevHub's own messages (the app setting): English, or Thai when I.th.
  const tr = (en, th) => (I.th ? th : en);
  const out = {
    tests: [],
    logs: [],
    errors: [],
    changes: { environment: {}, collection: {}, globals: {}, local: {} },
    headers: null,
  };
  globalThis.__out = out;
  const MAX_LOGS = 200;
  const MAX_LOG = 2000;

  const toStr = (v) =>
    v === undefined
      ? ''
      : typeof v === 'string'
        ? v
        : v === null
          ? 'null'
          : typeof v === 'object'
            ? JSON.stringify(v)
            : String(v);
  const fmt = (v) => {
    if (typeof v === 'string') return "'" + v + "'";
    if (v === undefined) return 'undefined';
    if (typeof v === 'function') return '[Function]';
    try {
      return JSON.stringify(v);
    } catch (e) {
      return String(v);
    }
  };
  const has = (o, k) => Object.prototype.hasOwnProperty.call(o, k);

  // --- variables -----------------------------------------------------------------------
  function scope(kind, base) {
    const data = Object.assign(Object.create(null), base);
    const api = {
      get: (k) => (has(data, k) ? data[k] : undefined),
      set: (k, v) => {
        k = String(k);
        data[k] = toStr(v);
        out.changes[kind][k] = data[k];
      },
      unset: (k) => {
        k = String(k);
        delete data[k];
        out.changes[kind][k] = null;
      },
      has: (k) => has(data, String(k)),
      clear: () => Object.keys(data).forEach(api.unset),
      toObject: () => Object.assign({}, data),
      replaceIn: (s) => replaceIn(String(s)),
      _data: data,
    };
    return api;
  }
  const environment = scope('environment', I.vars.environment);
  const collectionVariables = scope('collection', I.vars.collection);
  const globals = scope('globals', I.vars.globals);
  const local = scope('local', {});
  const lookup = (k) => {
    for (const s of [local, environment, collectionVariables, globals])
      if (s.has(k)) return s.get(k);
    return undefined;
  };
  function replaceIn(s, depth) {
    depth = depth || 0;
    if (depth > 5) return s;
    let changed = false;
    const r = s.replace(/\{\{\s*([^{}\s]+)\s*\}\}/g, (all, name) => {
      const v = lookup(name);
      if (v === undefined) return all;
      changed = true;
      return v;
    });
    return changed ? replaceIn(r, depth + 1) : r;
  }
  const variables = {
    get: lookup,
    set: local.set,
    unset: local.unset,
    has: (k) => lookup(String(k)) !== undefined,
    toObject: () =>
      Object.assign({}, globals._data, collectionVariables._data, environment._data, local._data),
    replaceIn: (s) => replaceIn(String(s)),
  };

  // --- headers -------------------------------------------------------------------------
  function headerList(pairs, writable) {
    const list = pairs.map((p) => ({ key: p[0], value: p[1] }));
    const find = (k) => list.findIndex((h) => h.key.toLowerCase() === String(k).toLowerCase());
    const touch = () => {
      if (writable) out.headers = list.map((h) => [h.key, h.value]);
    };
    const norm = (h, v) =>
      typeof h === 'string'
        ? v !== undefined
          ? { key: h, value: toStr(v) }
          : { key: h.split(':')[0].trim(), value: h.slice(h.indexOf(':') + 1).trim() }
        : { key: String(h.key), value: toStr(h.value) };
    const api = {
      get: (k) => {
        const i = find(k);
        return i < 0 ? undefined : list[i].value;
      },
      has: (k) => find(k) >= 0,
      toObject: () => list.reduce((o, h) => ((o[h.key.toLowerCase()] = h.value), o), {}),
      all: () => list.map((h) => Object.assign({}, h)),
      each: (fn) => list.forEach((h) => fn(Object.assign({}, h))),
      count: () => list.length,
    };
    if (writable) {
      api.add = (h, v) => {
        list.push(norm(h, v));
        touch();
      };
      api.upsert = (h, v) => {
        const n = norm(h, v);
        const i = find(n.key);
        if (i < 0) list.push(n);
        else list[i].value = n.value;
        touch();
      };
      api.remove = (k) => {
        const name = typeof k === 'string' ? k : k && k.key;
        for (let i = find(name); i >= 0; i = find(name)) list.splice(i, 1);
        touch();
      };
    }
    return api;
  }

  // --- assertions (chai-like subset) ---------------------------------------------------
  class AssertionError extends Error {
    constructor(m) {
      super(m);
      this.name = 'AssertionError';
    }
  }
  const typeOf = (v) => (v === null ? 'null' : Array.isArray(v) ? 'array' : typeof v);
  const deepEq = (a, b) => {
    if (a === b) return true;
    if (typeof a !== 'object' || typeof b !== 'object' || a === null || b === null)
      return Number.isNaN(a) && Number.isNaN(b);
    if (Array.isArray(a) !== Array.isArray(b)) return false;
    const ka = Object.keys(a);
    const kb = Object.keys(b);
    return ka.length === kb.length && ka.every((k) => has(b, k) && deepEq(a[k], b[k]));
  };
  const sizeOf = (v) =>
    v == null
      ? undefined
      : typeof v.length === 'number'
        ? v.length
        : typeof v === 'object'
          ? Object.keys(v).length
          : undefined;

  function expect(actual, message) {
    let neg = false;
    let deep = false;
    const prefix = message ? message + ': ' : '';
    const ok = (cond, msg) => {
      if (neg ? cond : !cond)
        throw new AssertionError(prefix + (neg ? msg.replace(/ to /, ' not to ') : msg));
      return a;
    };
    const a = {};
    for (const w of [
      'to',
      'be',
      'been',
      'is',
      'that',
      'which',
      'and',
      'has',
      'have',
      'with',
      'at',
      'of',
      'same',
      'but',
      'does',
      'still',
      'also',
    ])
      Object.defineProperty(a, w, { get: () => a });
    Object.defineProperty(a, 'not', { get: () => ((neg = !neg), a) });
    Object.defineProperty(a, 'deep', { get: () => ((deep = true), a) });
    const flag = (name, cond, msg) =>
      Object.defineProperty(a, name, { get: () => ok(cond(), msg) });
    flag('ok', () => !!actual, 'expected ' + fmt(actual) + ' to be truthy');
    flag('true', () => actual === true, 'expected ' + fmt(actual) + ' to be true');
    flag('false', () => actual === false, 'expected ' + fmt(actual) + ' to be false');
    flag('null', () => actual === null, 'expected ' + fmt(actual) + ' to be null');
    flag('undefined', () => actual === undefined, 'expected ' + fmt(actual) + ' to be undefined');
    flag('NaN', () => Number.isNaN(actual), 'expected ' + fmt(actual) + ' to be NaN');
    flag('exist', () => actual != null, 'expected ' + fmt(actual) + ' to exist');
    flag('empty', () => sizeOf(actual) === 0, 'expected ' + fmt(actual) + ' to be empty');
    const eq = (e) =>
      ok(
        deep ? deepEq(actual, e) : actual === e,
        'expected ' + fmt(actual) + ' to ' + (deep ? 'deeply ' : '') + 'equal ' + fmt(e),
      );
    a.equal = a.equals = a.eq = eq;
    a.eql = (e) => ok(deepEq(actual, e), 'expected ' + fmt(actual) + ' to deeply equal ' + fmt(e));
    a.a = a.an = (t) =>
      ok(typeOf(actual) === String(t).toLowerCase(), 'expected ' + fmt(actual) + ' to be a ' + t);
    a.instanceOf = a.instanceof = (C) =>
      ok(actual instanceof C, 'expected ' + fmt(actual) + ' to be an instance of ' + (C && C.name));
    a.include =
      a.includes =
      a.contain =
      a.contains =
        (x) =>
          ok(
            typeof actual === 'string'
              ? actual.indexOf(x) >= 0
              : Array.isArray(actual)
                ? actual.some((y) => (deep ? deepEq(y, x) : y === x))
                : actual && typeof actual === 'object' && typeof x === 'object'
                  ? Object.keys(x).every((k) => deepEq(actual[k], x[k]))
                  : false,
            'expected ' + fmt(actual) + ' to include ' + fmt(x),
          );
    a.property = function (k, v) {
      const present =
        actual != null &&
        (typeof actual === 'object' || typeof actual === 'function') &&
        k in Object(actual);
      if (arguments.length < 2)
        ok(present, 'expected ' + fmt(actual) + ' to have property ' + fmt(k));
      else
        ok(
          present && (deep ? deepEq(actual[k], v) : actual[k] === v),
          'expected ' + fmt(actual) + ' to have property ' + fmt(k) + ' of ' + fmt(v),
        );
      return present && !neg ? expect(actual[k]) : a;
    };
    a.keys = a.key = function () {
      const ks = Array.isArray(arguments[0]) ? arguments[0] : Array.prototype.slice.call(arguments);
      return ok(
        actual != null && ks.every((k) => has(actual, k)),
        'expected ' + fmt(actual) + ' to have keys ' + fmt(ks),
      );
    };
    a.lengthOf = a.length = (n) =>
      ok(
        sizeOf(actual) === n,
        'expected ' + fmt(actual) + ' to have a length of ' + n + ' but got ' + sizeOf(actual),
      );
    a.above =
      a.gt =
      a.greaterThan =
        (n) => ok(actual > n, 'expected ' + fmt(actual) + ' to be above ' + n);
    a.least = a.gte = (n) => ok(actual >= n, 'expected ' + fmt(actual) + ' to be at least ' + n);
    a.below =
      a.lt =
      a.lessThan =
        (n) => ok(actual < n, 'expected ' + fmt(actual) + ' to be below ' + n);
    a.most = a.lte = (n) => ok(actual <= n, 'expected ' + fmt(actual) + ' to be at most ' + n);
    a.within = (lo, hi) =>
      ok(
        actual >= lo && actual <= hi,
        'expected ' + fmt(actual) + ' to be within ' + lo + '..' + hi,
      );
    a.match = a.matches = (re) =>
      ok(new RegExp(re).test(String(actual)), 'expected ' + fmt(actual) + ' to match ' + re);
    a.oneOf = (list) =>
      ok(
        list.some((x) => (deep ? deepEq(x, actual) : x === actual)),
        'expected ' + fmt(actual) + ' to be one of ' + fmt(list),
      );
    a.string = (s) =>
      ok(
        typeof actual === 'string' && actual.indexOf(s) >= 0,
        'expected ' + fmt(actual) + ' to contain ' + fmt(s),
      );
    a.throw = a.throws = () => {
      let threw = false;
      try {
        actual();
      } catch (e) {
        threw = true;
      }
      return ok(threw, 'expected [Function] to throw');
    };
    return a;
  }
  expect.fail = (m) => {
    throw new AssertionError(m || 'expect.fail()');
  };

  // --- request / response --------------------------------------------------------------
  const reqHeaders = headerList(I.request.headers, I.event === 'prerequest');
  const request = {
    method: I.request.method,
    name: I.request.name,
    url: {
      toString: () => I.request.url,
      getHost: () => (I.request.url.match(/^[a-z]+:\/\/([^/?#:]*)/i) || [])[1] || '',
      getPath: () => I.request.url.replace(/^[a-z]+:\/\/[^/?#]*/i, '').split(/[?#]/)[0] || '/',
    },
    headers: reqHeaders,
    body: I.request.body,
    addHeader: (h) => reqHeaders.upsert(h),
    removeHeader: (k) => reqHeaders.remove(k),
  };

  let response;
  if (I.response) {
    const R = I.response;
    let parsed;
    const json = () => {
      if (parsed === undefined) parsed = JSON.parse(R.text == null ? '' : R.text);
      return parsed;
    };
    const st = (cond, msg) => {
      if (!cond) throw new AssertionError(msg);
    };
    const to = { have: {}, be: {}, not: { have: {}, be: {} } };
    to.have.status = (c) =>
      typeof c === 'number'
        ? st(R.code === c, 'expected response to have status code ' + c + ' but got ' + R.code)
        : st(
            R.status === c,
            'expected response to have status reason ' + fmt(c) + ' but got ' + fmt(R.status),
          );
    to.not.have.status = (c) => st(R.code !== c, 'expected response to not have status code ' + c);
    to.have.header = (k, v) => {
      const got = resHeaders.get(k);
      st(got !== undefined, 'expected response to have header ' + fmt(k));
      if (v !== undefined)
        st(
          got === v,
          'expected response header ' + fmt(k) + ' to be ' + fmt(v) + ' but got ' + fmt(got),
        );
    };
    to.have.body = (b) =>
      st(
        b === undefined ? !!R.text : R.text === b || (b instanceof RegExp && b.test(R.text)),
        'expected response body to match ' + fmt(b),
      );
    to.have.jsonBody = (path, v) => {
      let j;
      try {
        j = json();
      } catch (e) {
        throw new AssertionError(
          'expected response body to be a valid json but got error ' + e.message,
        );
      }
      if (path === undefined) return;
      const got = String(path)
        .split('.')
        .reduce((o, k) => (o == null ? undefined : o[k]), j);
      st(got !== undefined, 'expected response body json to have path ' + fmt(path));
      if (v !== undefined)
        st(deepEq(got, v), 'expected response body json at ' + fmt(path) + ' to equal ' + fmt(v));
    };
    to.have.responseTime = {};
    const range = (name, lo, hi) =>
      Object.defineProperty(to.be, name, {
        get: () =>
          st(
            R.code >= lo && R.code <= hi,
            'expected response code to be ' + name + ' but found ' + R.code,
          ),
      });
    range('ok', 200, 299);
    range('success', 200, 299);
    range('info', 100, 199);
    range('redirection', 300, 399);
    range('clientError', 400, 499);
    range('serverError', 500, 599);
    range('error', 400, 599);
    Object.defineProperty(to.be, 'notFound', {
      get: () => st(R.code === 404, 'expected response code to be 404 but found ' + R.code),
    });
    Object.defineProperty(to.be, 'json', { get: () => to.have.jsonBody() });
    const resHeaders = headerList(R.headers, false);
    response = {
      code: R.code,
      status: R.status,
      responseTime: R.responseTime,
      responseSize: R.size,
      headers: resHeaders,
      text: () => (R.text == null ? '' : R.text),
      json,
      to,
    };
  }

  // --- pm ------------------------------------------------------------------------------
  const pm = {
    info: { eventName: I.event, requestName: I.request.name, iteration: 0, iterationCount: 1 },
    environment: Object.assign({}, environment, { name: I.vars.environmentName || '' }),
    collectionVariables,
    globals,
    variables,
    request,
    response,
    expect,
    test(name, fn) {
      const t = { name: toStr(name), passed: true };
      try {
        if (typeof fn === 'function') fn(() => {});
      } catch (e) {
        t.passed = false;
        t.error = (e && e.message) || String(e);
      }
      out.tests.push(t);
    },
    sendRequest() {
      throw new Error(
        tr(
          'pm.sendRequest is not available in DevHub: scripts have no network',
          'pm.sendRequest ใช้ไม่ได้ใน DevHub: script ไม่มี network',
        ),
      );
    },
    cookies: { get: () => undefined, has: () => false, toObject: () => ({}) },
  };
  pm.test.skip = (name) => out.tests.push({ name: toStr(name), passed: true, skipped: true });

  const log = (level) =>
    function () {
      if (out.logs.length >= MAX_LOGS) return;
      const line = Array.prototype.map
        .call(arguments, (x) => (typeof x === 'string' ? x : fmt(x)))
        .join(' ');
      out.logs.push(
        (level === 'log' ? '' : level + ': ') +
          (line.length > MAX_LOG ? line.slice(0, MAX_LOG) + '…' : line),
      );
    };
  const console = {
    log: log('log'),
    info: log('info'),
    warn: log('warn'),
    error: log('error'),
    debug: log('debug'),
  };

  // Legacy Postman sandbox globals.
  const tests = {};
  const postman = {
    setEnvironmentVariable: environment.set,
    getEnvironmentVariable: environment.get,
    clearEnvironmentVariable: environment.unset,
    setGlobalVariable: globals.set,
    getGlobalVariable: globals.get,
    clearGlobalVariable: globals.unset,
    getResponseHeader: (k) => (response ? response.headers.get(k) : undefined),
  };
  const B64 = 'ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/';
  const btoa = (s) => {
    s = String(s);
    let o = '';
    for (let i = 0; i < s.length; i += 3) {
      const c = [s.charCodeAt(i), s.charCodeAt(i + 1), s.charCodeAt(i + 2)];
      if (c.some((x) => x > 255)) throw new Error('btoa: characters outside Latin1');
      const n = (c[0] << 16) | ((c[1] || 0) << 8) | (c[2] || 0);
      o +=
        B64[(n >> 18) & 63] +
        B64[(n >> 12) & 63] +
        (i + 1 < s.length ? B64[(n >> 6) & 63] : '=') +
        (i + 2 < s.length ? B64[n & 63] : '=');
    }
    return o;
  };
  const atob = (s) => {
    s = String(s).replace(/[\s=]+/g, '');
    let o = '';
    for (let i = 0; i < s.length; i += 4) {
      const n = [0, 1, 2, 3].map((j) => B64.indexOf(s[i + j] || 'A'));
      if (n.some((x) => x < 0)) throw new Error('atob: invalid base64');
      const v = (n[0] << 18) | (n[1] << 12) | (n[2] << 6) | n[3];
      o += String.fromCharCode((v >> 16) & 255);
      if (i + 2 < s.length) o += String.fromCharCode((v >> 8) & 255);
      if (i + 3 < s.length) o += String.fromCharCode(v & 255);
    }
    return o;
  };
  const require = (m) => {
    throw new Error(
      'require(' +
        fmt(m) +
        ') ' +
        tr('is not available in the DevHub sandbox', 'ใช้ไม่ได้ใน DevHub sandbox'),
    );
  };
  const legacy = I.response
    ? {
        responseBody: I.response.text == null ? '' : I.response.text,
        responseCode: { code: I.response.code, name: I.response.status },
        responseTime: I.response.responseTime,
      }
    : {};

  for (const s of I.scripts) {
    let fn;
    try {
      fn = new Function(
        'pm',
        'console',
        'tests',
        'postman',
        'btoa',
        'atob',
        'require',
        'responseBody',
        'responseCode',
        'responseTime',
        s.code,
      );
    } catch (e) {
      out.errors.push(
        s.where + ': ' + (e && e.name ? e.name + ': ' : '') + ((e && e.message) || String(e)),
      );
      continue;
    }
    try {
      fn(
        pm,
        console,
        tests,
        postman,
        btoa,
        atob,
        require,
        legacy.responseBody,
        legacy.responseCode,
        legacy.responseTime,
      );
    } catch (e) {
      out.errors.push(
        s.where + ': ' + (e && e.name ? e.name + ': ' : '') + ((e && e.message) || String(e)),
      );
    }
  }
  for (const k of Object.keys(tests)) out.tests.push({ name: k, passed: !!tests[k] });
})();
