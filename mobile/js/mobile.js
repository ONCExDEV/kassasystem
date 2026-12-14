// KASSA phone app: scan barcodes, view, add and edit products.
// Changes sync live with the register through its local server.

const mobileState = {
  token: null,
  categories: [],
  suppliers: [],
  fields: {}, // parts of a product that are switched off are false
  currentProduct: null, // product being shown or edited
  ws: null,
  formCancelTarget: 'scan',
  session: null, // active/paused/stopped scan session ({id, name, status}) or null
  startingSession: false // name field is open, waiting for confirmation
};

// Opened as /scan: what is scanned goes into the cart of the register.
const SCAN_APP = document.body.dataset.app === 'scan';
const TOKEN_KEY = SCAN_APP ? 'kassa_scan_token' : 'kassa_mobile_token';

function showView(name) {
  document.querySelectorAll('.view').forEach(v => v.classList.remove('active'));
  document.getElementById('view-' + name).classList.add('active');
  if (name === 'scan') Scanner.show(); else Scanner.hide();
  window.scrollTo(0, 0);
}
function loadToken() {
  const params = new URLSearchParams(window.location.search);
  const fromUrl = params.get('token');
  if (fromUrl) {
    localStorage.setItem(TOKEN_KEY, fromUrl);
    if (params.get('session')) localStorage.setItem('kassa_mobile_session_id', params.get('session'));
    window.history.replaceState({}, '', window.location.pathname);
  }
  return localStorage.getItem(TOKEN_KEY);
}
async function api(path, options = {}) {
  const res = await fetch('/api' + path, {
    ...options,
    headers: {
      'Content-Type': 'application/json',
      'Authorization': 'Bearer ' + mobileState.token,
      ...(options.headers || {})
    },
    body: options.body ? JSON.stringify(options.body) : undefined
  });
  if (!res.ok) {
    const data = await res.json().catch(() => ({}));
    const error = new Error(data.error || (t('Server error') + ' (' + res.status + ')'));
    error.status = res.status;
    throw error;
  }
  if (res.status === 204) return null;
  return res.json();
}
function connectWebSocket() {
  const protocol = window.location.protocol === 'https:' ? 'wss:' : 'ws:';
  const ws = new WebSocket(`${protocol}//${window.location.host}/?token=${encodeURIComponent(mobileState.token)}`);
  mobileState.ws = ws;

  ws.addEventListener('open', () => setConnStatus(true));
  ws.addEventListener('close', () => { setConnStatus(false); setTimeout(connectWebSocket, 2000); });
  ws.addEventListener('error', () => ws.close());

  ws.addEventListener('message', async (event) => {
    const msg = JSON.parse(event.data);
    if (msg.type === 'access') return; // only for the register itself
    if (msg.type === 'categories') mobileState.categories = await api('/categories');
    if (msg.type === 'suppliers') mobileState.suppliers = await api('/suppliers');
    if (msg.type === 'fields') await loadFields();
    populateCategorySelect();
    populateSupplierSelect();
    if (msg.type === 'products' && mobileState.currentProduct && msg.payload) {
      if (msg.payload.deletedId === mobileState.currentProduct.id) {
        mobileState.currentProduct = null;
        hideResult();
        if (document.getElementById('view-detail').classList.contains('active')) showView('scan');
      } else if (msg.payload.id === mobileState.currentProduct.id) {
        mobileState.currentProduct = msg.payload;
        if (document.getElementById('view-detail').classList.contains('active')) renderDetail(msg.payload);
        if (document.getElementById('scan-result').style.display !== 'none') {
          const session = document.getElementById('result-session').textContent;
          showResult(msg.payload);
          document.getElementById('result-session').textContent = session;
        }
      }
    }
  });
}

/** Hidden fields keep their value, so saving does not change them. */
async function loadFields() {
  mobileState.fields = await api('/fields');
  document.querySelectorAll('[data-field]').forEach(el => {
    el.classList.toggle('off', mobileState.fields[el.dataset.field] === false);
  });
}

function setConnStatus(online) {
  document.getElementById('conn-dot').classList.toggle('online', online);
  document.getElementById('conn-label').textContent = online ? t('connected') : t('not connected');
}
function setupScanner() {
  const status = document.getElementById('scan-status');
  const retry = document.getElementById('btn-camera-retry');
  const zoomRow = document.getElementById('zoom-row');
  const torch = document.getElementById('btn-torch');
  const slider = document.getElementById('zoom-slider');

  const showZoom = () => {
    slider.value = Scanner.zoom;
    document.getElementById('zoom-value').textContent = Scanner.zoom.toFixed(1).replace('.0', '').replace('.', ',') + '×';
  };
  const zoomTo = value => {
    Scanner.setZoom(value);
    localStorage.setItem('kassa_mobile_zoom', String(Scanner.zoom));
    showZoom();
  };

  Scanner.zoom = parseFloat(localStorage.getItem('kassa_mobile_zoom')) || 2;
  Scanner.onCode = code => {
    if (SCAN_APP) { scanForRegister(code); return; }
    flashFrame(); Beep.play(); lookupBarcode(code);
  };
  Scanner.onState = state => {
    const ready = state === 'ready';
    const busy = state === 'starting';
    status.className = 'status-msg' + (ready || busy ? '' : ' error');
    status.textContent = ready ? '' : busy ? t('Starting camera...')
      : state === 'insecure' ? t('Camera not available: this connection is not secure (https). Open the page again with the QR code on the register.')
      : state === 'NotAllowedError' ? t('The camera is not allowed. Allow it for this website in the settings of your browser, or type the barcode.')
      : t('No camera access, type the barcode instead.') + ' (' + state + ')';
    retry.style.display = ready || busy || state === 'insecure' ? 'none' : '';
    zoomRow.style.display = ready ? 'flex' : 'none';
    torch.style.display = ready && Scanner.canTorch() ? 'flex' : 'none';
    torch.classList.remove('on');
    if (ready) { slider.max = Scanner.maxZoom(); showZoom(); }
  };

  slider.addEventListener('input', () => zoomTo(parseFloat(slider.value)));
  document.getElementById('zoom-out').addEventListener('click', () => zoomTo(Scanner.zoom - 0.5));
  document.getElementById('zoom-in').addEventListener('click', () => zoomTo(Scanner.zoom + 0.5));
  torch.addEventListener('click', async () => torch.classList.toggle('on', await Scanner.setTorch(!Scanner.torch)));
  retry.addEventListener('click', () => Scanner.show());
}

function flashFrame() {
  const frame = document.getElementById('scan-frame');
  frame.classList.remove('hit');
  void frame.offsetWidth; // restarts the animation
  frame.classList.add('hit');
}

/** The same product can be stored with or without the leading zero of a UPC code. */
function spellings(code) {
  if (/^0\d{12}$/.test(code)) return [code, code.slice(1)];
  if (/^\d{12}$/.test(code)) return [code, '0' + code];
  return [code];
}

let lastScanned = '';
/** Sends a barcode to the register, which puts the product in the cart. */
async function scanForRegister(code) {
  const number = ++lookupNumber;
  const statusEl = document.getElementById('scan-status');
  statusEl.className = 'status-msg';
  try {
    const found = await api('/scan', { method: 'POST', body: { code } });
    flashFrame();
    Beep.play();
    if (number !== lookupNumber) return;
    lastScanned = code;
    statusEl.textContent = '';
    document.getElementById('result-name').textContent = found.name;
    document.getElementById('result-price').textContent = euro(found.price);
    document.getElementById('result-meta').textContent = t('Total on the register') + ': ' + euro(found.total);
    document.getElementById('result-session').textContent = '✓ ' + t('In the cart') + ': ' + String(found.quantity).replace('.', ',') + '×';
    document.getElementById('scan-result').style.display = '';
  } catch (err) {
    Beep.play(false);
    if (err.status === 401) { showView('token-gate'); return; }
    if (number !== lookupNumber) return;
    hideResult();
    statusEl.className = 'status-msg error';
    statusEl.textContent = err.status ? err.message
      : t('The register cannot be reached. Is it switched on and is this phone on the same Wi-Fi?');
  }
}

let lookupNumber = 0;
async function lookupBarcode(code) {
  const number = ++lookupNumber;
  const statusEl = document.getElementById('scan-status');
  statusEl.className = 'status-msg';
  statusEl.textContent = t('Searching for') + ' ' + code + '...';
  try {
    let product = null;
    for (const spelling of spellings(code)) {
      try {
        product = await api('/products/barcode/' + encodeURIComponent(spelling));
        break;
      } catch (err) {
        if (err.status !== 404) throw err;
      }
    }
    if (number !== lookupNumber) return; // something else was scanned meanwhile
    statusEl.textContent = '';
    if (!product) {
      hideResult();
      openProductForm(null, code);
      return;
    }
    mobileState.currentProduct = product;
    showResult(product);
    await noteInSession(product.id);
  } catch (err) {
    if (number !== lookupNumber) return;
    statusEl.className = 'status-msg error';
    statusEl.textContent = t('The register cannot be reached. Is it switched on and is this phone on the same Wi-Fi?');
  }
}

function euro(amount) { return '€' + Number(amount).toFixed(2).replace('.', ','); }

/** A found product appears below the camera, so you can go on scanning. */
function showResult(p) {
  document.getElementById('result-name').textContent = p.name;
  document.getElementById('result-price').textContent = euro(p.price);
  document.getElementById('result-meta').textContent = [p.barcode, p.track_stock && mobileState.fields.stock !== false ? t('Stock') + ': ' + p.stock : ''].filter(Boolean).join(' · ');
  document.getElementById('result-session').textContent = '';
  document.getElementById('scan-result').style.display = '';
}
function hideResult() { document.getElementById('scan-result').style.display = 'none'; }

async function noteInSession(productId) {
  const added = await addToActiveSessionIfNeeded(productId);
  if (added && mobileState.currentProduct && mobileState.currentProduct.id === productId) {
    document.getElementById('result-session').textContent = '✓ ' + t('Added to session') + ' ' + mobileState.session.name;
  }
}

function loadStoredSessionId() {
  const raw = localStorage.getItem('kassa_mobile_session_id');
  return raw ? parseInt(raw, 10) : null;
}

function storeSessionId(id) {
  if (id) localStorage.setItem('kassa_mobile_session_id', String(id));
  else localStorage.removeItem('kassa_mobile_session_id');
}

async function refreshCurrentSession() {
  const storedId = loadStoredSessionId();
  if (!storedId) { mobileState.session = null; renderSessionUI(); return; }
  try {
    const sessions = await api('/scan-sessions');
    const found = sessions.find(s => s.id === storedId);
    mobileState.session = found || null;
    if (!found) storeSessionId(null);
  } catch (err) {
  }
  renderSessionUI();
}

function sessionStatusLabel(status) {
  return status === 'active' ? t('active') : status === 'paused' ? t('paused') : t('stopped');
}

function renderSessionUI() {
  const s = mobileState.session;
  const info = document.getElementById('session-info');
  const nameRow = document.getElementById('session-name-row');
  const btnStart = document.getElementById('btn-session-start');
  const btnResume = document.getElementById('btn-session-resume');
  const btnPause = document.getElementById('btn-session-pause');
  const btnStop = document.getElementById('btn-session-stop');

  nameRow.style.display = mobileState.startingSession ? '' : 'none';

  if (!s) {
    info.textContent = t('No active session');
    btnStart.style.display = '';
    btnResume.style.display = 'none';
    btnPause.style.display = 'none';
    btnStop.style.display = 'none';
    return;
  }

  info.innerHTML = t('Session') + ': <span class="session-name">' + escapeHtml(s.name) +
    '</span> (<span class="session-status">' + sessionStatusLabel(s.status) + '</span>)';

  btnStart.style.display = s.status === 'stopped' ? '' : 'none';
  btnResume.style.display = s.status !== 'active' ? '' : 'none';
  btnPause.style.display = s.status === 'active' ? '' : 'none';
  btnStop.style.display = s.status !== 'stopped' ? '' : 'none';
}

function beginStartSession() {
  mobileState.startingSession = true;
  const input = document.getElementById('session-name-input');
  input.value = '';
  document.getElementById('btn-session-start').textContent = t('Confirm name');
  renderSessionUI();
  input.focus();
}

async function confirmStartSession() {
  const input = document.getElementById('session-name-input');
  const name = input.value.trim();
  if (!name) { input.focus(); return; }
  try {
    const session = await api('/scan-sessions', { method: 'POST', body: { name } });
    mobileState.session = session;
    mobileState.startingSession = false;
    storeSessionId(session.id);
    document.getElementById('btn-session-start').textContent = t('Start session');
    renderSessionUI();
  } catch (err) {
    alert(err.message);
  }
}

async function pauseSession() {
  if (!mobileState.session) return;
  mobileState.session = await api('/scan-sessions/' + mobileState.session.id + '/pause', { method: 'POST' });
  renderSessionUI();
}

async function resumeSession() {
  if (!mobileState.session) return;
  mobileState.session = await api('/scan-sessions/' + mobileState.session.id + '/resume', { method: 'POST' });
  renderSessionUI();
}

async function stopSession() {
  if (!mobileState.session) return;
  mobileState.session = await api('/scan-sessions/' + mobileState.session.id + '/stop', { method: 'POST' });
  renderSessionUI();
}
async function addToActiveSessionIfNeeded(productId) {
  if (!mobileState.session || mobileState.session.status !== 'active') return false;
  try {
    await api('/scan-sessions/' + mobileState.session.id + '/products', { method: 'POST', body: { product_id: productId } });
    return true;
  } catch (err) {
    console.error('Could not link product to session:', err);
    return false;
  }
}
let allSessionsCache = [];

async function openSessionsView() {
  showView('sessions');
  document.getElementById('sessions-search').value = '';
  document.getElementById('sessions-list').innerHTML = '<div class="status-msg">' + t('Loading...') + '</div>';
  try {
    allSessionsCache = await api('/scan-sessions');
  } catch (err) {
    allSessionsCache = [];
  }
  renderSessionsList();
}

function renderSessionsList() {
  const term = document.getElementById('sessions-search').value.trim().toLowerCase();
  const list = document.getElementById('sessions-list');
  const filtered = allSessionsCache.filter(s => !term || s.name.toLowerCase().includes(term));

  if (filtered.length === 0) {
    list.innerHTML = '<div class="status-msg">' + t('No sessions found') + '</div>';
    return;
  }

  list.innerHTML = filtered.map(s => `
    <div class="card session-list-item" data-session-id="${s.id}">
      <div class="session-list-info">
        <div class="session-list-name">${escapeHtml(s.name)}</div>
        <div class="session-list-meta">${sessionStatusLabel(s.status)} &middot; ${s.product_count} ${s.product_count === 1 ? t('product') : t('products')}</div>
      </div>
      <div class="session-list-actions">
        <button class="btn-secondary" data-open-session="${s.id}">${t('Open')}</button>
        <button class="btn-secondary btn-danger" data-delete-session="${s.id}">${t('Delete')}</button>
      </div>
    </div>
  `).join('');

  list.querySelectorAll('[data-open-session]').forEach(btn => {
    btn.addEventListener('click', () => selectSession(parseInt(btn.dataset.openSession, 10)));
  });
  list.querySelectorAll('[data-delete-session]').forEach(btn => {
    btn.addEventListener('click', () => deleteSessionWithConfirm(parseInt(btn.dataset.deleteSession, 10)));
  });
}
function selectSession(id) {
  const session = allSessionsCache.find(s => s.id === id);
  if (!session) return;
  mobileState.session = session;
  storeSessionId(session.id);
  renderSessionUI();
  showView('scan');
}
async function deleteSessionWithConfirm(id) {
  const session = allSessionsCache.find(s => s.id === id);
  if (!session) return;
  const count = session.product_count || 0;

  if (!confirm(t('Delete this session? Its list of products is lost, the products themselves are kept.') + '\n\n' + session.name + ' (' + count + ')')) return;
  if (!confirm(t('This cannot be undone. Are you sure?'))) return;

  try {
    await api('/scan-sessions/' + id, { method: 'DELETE' });
    if (mobileState.session && mobileState.session.id === id) {
      mobileState.session = null;
      storeSessionId(null);
      renderSessionUI();
    }
    allSessionsCache = allSessionsCache.filter(s => s.id !== id);
    renderSessionsList();
  } catch (err) {
    alert(err.message);
  }
}
function renderDetail(p) {
  document.getElementById('detail-name').textContent = p.name;
  document.getElementById('detail-price').textContent = euro(p.price);
  document.getElementById('detail-barcode').textContent = p.barcode || '-';
  const cat = mobileState.categories.find(c => c.id === p.category_id);
  document.getElementById('detail-category').textContent = cat ? cat.name : t('No category');
  document.getElementById('detail-tax').textContent = p.tax_rate + '%';
  document.getElementById('detail-stock').textContent = p.track_stock ? p.stock : t('Not tracked');
  const sup = mobileState.suppliers.find(s => s.id === p.supplier_id);
  document.getElementById('detail-supplier').textContent = sup ? sup.name : t('None');
}
function populateCategorySelect() {
  const select = document.getElementById('product-category');
  const current = select.value;
  select.innerHTML = '<option value="">' + t('No category') + '</option>' +
    mobileState.categories.map(c => `<option value="${c.id}">${escapeHtml(c.name)}</option>`).join('');
  select.value = current;
}

function populateSupplierSelect() {
  const select = document.getElementById('product-supplier');
  const current = select.value;
  select.innerHTML = '<option value="">' + t('None') + '</option>' +
    mobileState.suppliers.map(s => `<option value="${s.id}">${escapeHtml(s.name)}</option>`).join('');
  select.value = current;
}

function escapeHtml(str) {
  return String(str).replace(/[&<>"']/g, c => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c]));
}
function generateEAN13() {
  let digits = '20';
  for (let i = 0; i < 10; i++) digits += Math.floor(Math.random() * 10);
  let sum = 0;
  for (let i = 0; i < 12; i++) sum += parseInt(digits[i], 10) * (i % 2 === 0 ? 1 : 3);
  const check = (10 - (sum % 10)) % 10;
  return digits + check;
}

/** The VAT rate that was used last is the one for the next new product. */
function lastTax() {
  const rate = localStorage.getItem('kassa_mobile_tax');
  return ['21', '9', '0'].includes(rate) ? rate : '21';
}
/** Only looking at or renaming an old product is not choosing a rate. */
function rememberTax(before, rate) {
  if (!before || Number(before.tax_rate) !== rate) localStorage.setItem('kassa_mobile_tax', String(rate));
}

function openProductForm(product, prefillBarcode) {
  mobileState.formCancelTarget = document.getElementById('view-detail').classList.contains('active') ? 'detail' : 'scan';
  document.getElementById('form-title').textContent = product ? t('Edit product') : t('New product');
  document.getElementById('product-id').value = product ? product.id : '';
  document.getElementById('product-name').value = product ? product.name : '';
  document.getElementById('product-price').value = product ? product.price : '';
  document.getElementById('product-tax').value = product ? product.tax_rate : lastTax();
  document.getElementById('product-category').value = product && product.category_id ? product.category_id : '';
  document.getElementById('product-barcode').value = product ? (product.barcode || '') : (prefillBarcode || '');
  document.getElementById('product-track-stock').checked = product ? !!product.track_stock : false;
  document.getElementById('product-stock').value = product ? product.stock : 0;
  document.getElementById('product-supplier').value = product && product.supplier_id ? product.supplier_id : '';
  document.getElementById('product-low-stock').value = product && product.low_stock_threshold != null ? product.low_stock_threshold : '';
  document.getElementById('form-status').textContent = '';
  showView('form');
}

async function saveProductForm() {
  const statusEl = document.getElementById('form-status');
  const id = document.getElementById('product-id').value;
  const name = document.getElementById('product-name').value.trim();
  if (!name) { statusEl.className = 'status-msg error'; statusEl.textContent = t('Enter a name'); return; }

  const payload = {
    name,
    price: parseFloat(document.getElementById('product-price').value) || 0,
    tax_rate: parseFloat(document.getElementById('product-tax').value),
    category_id: document.getElementById('product-category').value ? parseInt(document.getElementById('product-category').value, 10) : null,
    barcode: document.getElementById('product-barcode').value.trim() || null,
    track_stock: document.getElementById('product-track-stock').checked,
    stock: parseFloat(document.getElementById('product-stock').value) || 0,
    supplier_id: document.getElementById('product-supplier').value ? parseInt(document.getElementById('product-supplier').value, 10) : null,
    low_stock_threshold: document.getElementById('product-low-stock').value === '' ? null : parseFloat(document.getElementById('product-low-stock').value),
    active: true
  };

  const before = id ? mobileState.currentProduct : null;
  try {
    const saved = id ? await api('/products/' + id, { method: 'PUT', body: payload }) : await api('/products', { method: 'POST', body: payload });
    rememberTax(before, payload.tax_rate);
    mobileState.currentProduct = saved;
    renderDetail(saved);
    showResult(saved);
    showView(mobileState.formCancelTarget);
    await noteInSession(saved.id);
  } catch (err) {
    statusEl.className = 'status-msg error';
    statusEl.textContent = err.message;
  }
}
function initEvents() {
  document.getElementById('btn-manual-lookup').addEventListener('click', () => {
    const code = document.getElementById('manual-barcode').value.trim();
    if (!code) return;
    document.getElementById('manual-barcode').value = '';
    document.getElementById('manual-barcode').blur(); // puts the keyboard away
    if (SCAN_APP) scanForRegister(code); else lookupBarcode(code);
  });
  document.getElementById('btn-one-more').addEventListener('click', () => scanForRegister(lastScanned));
  document.getElementById('btn-scan-app').addEventListener('click', () => { location.href = '/scan?token=' + encodeURIComponent(mobileState.token); });
  document.getElementById('manual-barcode').addEventListener('keydown', e => {
    if (e.key === 'Enter') document.getElementById('btn-manual-lookup').click();
  });
  document.getElementById('btn-result-detail').addEventListener('click', () => { renderDetail(mobileState.currentProduct); showView('detail'); });
  document.getElementById('btn-result-edit').addEventListener('click', () => openProductForm(mobileState.currentProduct));
  document.getElementById('btn-phone-setup').addEventListener('click', openGuide);
  document.getElementById('tip').addEventListener('click', openGuide);
  document.querySelectorAll('.btn-check-trust').forEach(b => b.addEventListener('click', checkTrust));
  document.querySelectorAll('.btn-guide-later').forEach(b => b.addEventListener('click', () => { remember('trust'); showView('scan'); }));
  document.getElementById('btn-camera-done').addEventListener('click', () => { remember('camera'); showView('scan'); });
  document.getElementById('btn-new-product-direct').addEventListener('click', () => openProductForm(null, ''));
  document.getElementById('btn-edit-product').addEventListener('click', () => openProductForm(mobileState.currentProduct));
  document.getElementById('btn-back-to-scan').addEventListener('click', () => showView('scan'));
  document.getElementById('btn-cancel-form').addEventListener('click', () => {
    showView(mobileState.formCancelTarget || 'scan');
  });
  document.getElementById('btn-save-product').addEventListener('click', saveProductForm);
  document.getElementById('btn-generate-barcode').addEventListener('click', () => {
    document.getElementById('product-barcode').value = generateEAN13();
  });

  document.getElementById('btn-session-start').addEventListener('click', () => {
    if (mobileState.startingSession) confirmStartSession(); else beginStartSession();
  });
  document.getElementById('session-name-input').addEventListener('keydown', (e) => {
    if (e.key === 'Enter') confirmStartSession();
  });
  document.getElementById('btn-session-resume').addEventListener('click', resumeSession);
  document.getElementById('btn-session-pause').addEventListener('click', pauseSession);
  document.getElementById('btn-session-stop').addEventListener('click', stopSession);

  document.getElementById('btn-session-browse').addEventListener('click', openSessionsView);
  document.getElementById('btn-sessions-back').addEventListener('click', () => showView('scan'));
  document.getElementById('sessions-search').addEventListener('input', renderSessionsList);
}

// The register has a fixed address, kassa.local. A phone can only use it after
// its certificate has been installed, so the first visit is by number.
const FIXED_HOST = 'kassa.local';
const onFixedHost = () => location.hostname === FIXED_HOST;

/** Goes to the fixed address when this phone trusts it and it is this register. */
async function moveToFixedHost() {
  if (onFixedHost()) return false;
  const base = 'https://' + FIXED_HOST + ':' + location.port;
  const stop = new AbortController();
  const timer = setTimeout(() => stop.abort(), 5000);
  try {
    const answer = await (await fetch(base + '/hello', { signal: stop.signal, cache: 'no-store' })).json();
    if (answer.name !== document.body.dataset.authority) return false;
    const session = localStorage.getItem('kassa_mobile_session_id');
    location.replace(base + (SCAN_APP ? '/scan' : '/') + '?token=' + encodeURIComponent(mobileState.token) + (session ? '&session=' + session : ''));
    return true;
  } catch (err) {
    return false;
  } finally {
    clearTimeout(timer);
  }
}

async function checkTrust() {
  const status = document.getElementById('trust-status');
  status.className = 'status-msg';
  status.textContent = t('Checking...');
  if (await moveToFixedHost()) return;
  status.className = 'status-msg error';
  status.textContent = t('Not yet. Check the steps and make sure this phone is on the same Wi-Fi as the register.');
}

function openGuide() { showView(onFixedHost() ? 'camera' : 'trust'); }

function remember(what) {
  localStorage.setItem('kassa_mobile_done_' + what, '1');
  showTip();
}
function showTip() {
  const what = onFixedHost() ? 'camera' : 'trust';
  document.getElementById('tip').style.display = localStorage.getItem('kassa_mobile_done_' + what) ? 'none' : '';
  document.getElementById('tip-text').textContent = what === 'trust'
    ? t('Tired of the warning? Let your phone trust the register.')
    : t('Tired of the camera question? Allow it for good.');
}

/** Includes the pairing, so that an icon on the home screen works by itself. */
function addManifest() {
  const link = document.createElement('link');
  link.rel = 'manifest';
  link.href = 'manifest.json?token=' + encodeURIComponent(mobileState.token) + (SCAN_APP ? '&app=scan' : '');
  document.head.appendChild(link);
}

async function init() {
  document.body.classList.add(/Android/i.test(navigator.userAgent) ? 'android' : 'iphone');
  mobileState.token = loadToken();
  initEvents();
  setupScanner();

  if (!mobileState.token) {
    showView('token-gate');
    return;
  }
  addManifest();
  showTip();

  try {
    if (SCAN_APP) {
      await api('/scan');
    } else {
      mobileState.categories = await api('/categories');
      mobileState.suppliers = await api('/suppliers');
      await loadFields();
    }
  } catch (err) {
    if (err.status === 401) { showView('token-gate'); return; }
    setConnStatus(false);
    setTimeout(() => location.reload(), 4000); // the register may still be starting
    return;
  }
  populateCategorySelect();
  populateSupplierSelect();
  // Before the camera starts, so that permission is asked for one address only.
  if (await moveToFixedHost()) return;
  connectWebSocket();
  if (!SCAN_APP) await refreshCurrentSession();
  showView('scan');
}

document.addEventListener('DOMContentLoaded', () => { translatePage(); init(); });
