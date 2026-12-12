// KASSA phone app: scan barcodes, view, add and edit products.
// Changes sync live with the register through its local server.

const mobileState = {
  token: null,
  categories: [],
  suppliers: [],
  currentProduct: null, // product being shown or edited
  ws: null,
  scanControls: null, // ZXing controls of the running scan
  scanning: false,
  torchOn: false,
  formCancelTarget: 'scan',
  session: null, // active/paused/stopped scan session ({id, name, status}) or null
  startingSession: false // name field is open, waiting for confirmation
};

function showView(name) {
  document.querySelectorAll('.view').forEach(v => v.classList.remove('active'));
  document.getElementById('view-' + name).classList.add('active');
  if (name === 'scan') startScanner(); else stopScanner();
}
function loadToken() {
  const params = new URLSearchParams(window.location.search);
  const fromUrl = params.get('token');
  if (fromUrl) {
    localStorage.setItem('kassa_mobile_token', fromUrl);
    window.history.replaceState({}, '', window.location.pathname);
  }
  return localStorage.getItem('kassa_mobile_token');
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
    throw new Error(data.error || (t('Server error') + ' (' + res.status + ')'));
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
    if (msg.type === 'categories') mobileState.categories = await api('/categories');
    if (msg.type === 'suppliers') mobileState.suppliers = await api('/suppliers');
    populateCategorySelect();
    populateSupplierSelect();
    if (msg.type === 'products' && mobileState.currentProduct && msg.payload) {
      if (msg.payload.deletedId === mobileState.currentProduct.id) {
        mobileState.currentProduct = null;
        showView('scan');
      } else if (msg.payload.id === mobileState.currentProduct.id) {
        mobileState.currentProduct = msg.payload;
        if (document.getElementById('view-detail').classList.contains('active')) renderDetail(msg.payload);
      }
    }
  });
}

function setConnStatus(online) {
  document.getElementById('conn-dot').classList.toggle('online', online);
  document.getElementById('conn-label').textContent = online ? t('connected') : t('not connected');
}
let zxingReader = null;
function getZxingReader() {
  if (!zxingReader) {
    const hints = new Map();
    hints.set(2 /* DecodeHintType.POSSIBLE_FORMATS */, [
      ZXingBrowser.BarcodeFormat.EAN_13,
      ZXingBrowser.BarcodeFormat.EAN_8,
      ZXingBrowser.BarcodeFormat.UPC_A,
      ZXingBrowser.BarcodeFormat.UPC_E,
      ZXingBrowser.BarcodeFormat.CODE_128
    ]);
    zxingReader = new ZXingBrowser.BrowserMultiFormatReader(hints);
  }
  return zxingReader;
}

async function startScanner() {
  const statusEl = document.getElementById('scan-status');
  statusEl.className = 'status-msg';

  if (typeof ZXingBrowser === 'undefined') {
    statusEl.textContent = t('The scanner could not be loaded, use the input field above.');
    return;
  }
  if (mobileState.scanning) return;
  if (!window.isSecureContext || !navigator.mediaDevices) {
    statusEl.className = 'status-msg error';
    statusEl.textContent = t('Camera not available: this connection is not secure (https). Open the page again with the QR code and accept the certificate warning.');
    return;
  }

  try {
    mobileState.scanning = true;
    statusEl.textContent = t('Starting camera...');
    const video = document.getElementById('scan-video');
    const reader = getZxingReader();
    const controls = await reader.decodeFromConstraints(
      { video: { facingMode: 'environment' } },
      video,
      (result, err, ctrl) => {
        if (result && mobileState.scanning) {
          mobileState.scanning = false;
          ctrl.stop();
          mobileState.scanControls = null;
          lookupBarcode(result.getText());
        }
      }
    );
    mobileState.scanControls = controls;
    statusEl.textContent = '';
    setupTorchButton(controls);
    setupZoomSlider(controls);
  } catch (err) {
    mobileState.scanning = false;
    statusEl.className = 'status-msg error';
    statusEl.textContent = t('No camera access, use the input field above.') + ' (' + (err && err.name ? err.name : '?') + ')';
  }
}

function stopScanner() {
  mobileState.scanning = false;
  if (mobileState.scanControls) {
    mobileState.scanControls.stop();
    mobileState.scanControls = null;
  }
  mobileState.torchOn = false;
  document.getElementById('btn-torch').style.display = 'none';
  document.getElementById('btn-torch').classList.remove('on');
  document.getElementById('zoom-row').style.display = 'none';
}
function setupTorchButton(controls) {
  const btn = document.getElementById('btn-torch');
  if (typeof controls.switchTorch !== 'function') {
    btn.style.display = 'none';
    return;
  }
  btn.style.display = 'flex';
  btn.onclick = async () => {
    mobileState.torchOn = !mobileState.torchOn;
    try {
      await controls.switchTorch(mobileState.torchOn);
      btn.classList.toggle('on', mobileState.torchOn);
    } catch (err) {
      mobileState.torchOn = false;
    }
  };
}
function setupZoomSlider(controls) {
  const row = document.getElementById('zoom-row');
  const slider = document.getElementById('zoom-slider');
  try {
    const caps = controls.streamVideoCapabilitiesGet(() => true);
    if (!caps || !caps.zoom) {
      row.style.display = 'none';
      return;
    }
    slider.min = caps.zoom.min;
    slider.max = caps.zoom.max;
    slider.step = caps.zoom.step || 0.1;
    slider.value = caps.zoom.min;
    row.style.display = 'flex';
    slider.oninput = () => {
      controls.streamVideoConstraintsApply({ advanced: [{ zoom: parseFloat(slider.value) }] }, () => true).catch(() => {});
    };
  } catch (err) {
    row.style.display = 'none';
  }
}

async function lookupBarcode(code) {
  const statusEl = document.getElementById('scan-status');
  statusEl.className = 'status-msg';
  statusEl.textContent = t('Searching for') + ' ' + code + '...';
  try {
    const product = await api('/products/barcode/' + encodeURIComponent(code));
    mobileState.currentProduct = product;
    renderDetail(product);
    showView('detail');
    addToActiveSessionIfNeeded(product.id);
  } catch (err) {
    openProductForm(null, code);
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
  if (!mobileState.session || mobileState.session.status !== 'active') return;
  try {
    await api('/scan-sessions/' + mobileState.session.id + '/products', { method: 'POST', body: { product_id: productId } });
  } catch (err) {
    console.error('Could not link product to session:', err);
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
  document.getElementById('detail-price').textContent = '€' + Number(p.price).toFixed(2).replace('.', ',');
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

function openProductForm(product, prefillBarcode) {
  mobileState.formCancelTarget = product ? 'detail' : 'scan';
  document.getElementById('form-title').textContent = product ? t('Edit product') : t('New product');
  document.getElementById('product-id').value = product ? product.id : '';
  document.getElementById('product-name').value = product ? product.name : '';
  document.getElementById('product-price').value = product ? product.price : '';
  document.getElementById('product-tax').value = product ? product.tax_rate : '21';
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

  try {
    const saved = id ? await api('/products/' + id, { method: 'PUT', body: payload }) : await api('/products', { method: 'POST', body: payload });
    mobileState.currentProduct = saved;
    renderDetail(saved);
    showView('detail');
    addToActiveSessionIfNeeded(saved.id);
  } catch (err) {
    statusEl.className = 'status-msg error';
    statusEl.textContent = err.message;
  }
}
function initEvents() {
  document.getElementById('btn-manual-lookup').addEventListener('click', () => {
    const code = document.getElementById('manual-barcode').value.trim();
    if (code) lookupBarcode(code);
  });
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

async function init() {
  mobileState.token = loadToken();
  initEvents();

  if (!mobileState.token) {
    showView('token-gate');
    return;
  }

  try {
    mobileState.categories = await api('/categories');
    mobileState.suppliers = await api('/suppliers');
    populateCategorySelect();
    populateSupplierSelect();
    connectWebSocket();
    await refreshCurrentSession();
    showView('scan');
  } catch (err) {
    showView('token-gate');
  }
}

document.addEventListener('DOMContentLoaded', () => { translatePage(); init(); });
