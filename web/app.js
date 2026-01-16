const API_BASE = '/api/v1';

const state = {
  currentUser: null,
  currentRoom: null,
  users: [],
  rooms: [],
  inbox: [],
  messages: [],
  chatHistory: {},
  debugState: null,
  isOffline: false,
  autoAck: true,
};

// --- API ---

const api = {
  async request(method, endpoint, body) {
    const headers = { 'Content-Type': 'application/json' };
    const config = { method, headers };
    if (body) config.body = JSON.stringify(body);

    try {
      const res = await fetch(`${API_BASE}${endpoint}`, config);
      if (!res.ok) throw new Error(await res.text());
      return res.headers.get('content-length') === '0' || res.status === 204 ? null : await res.json();
    } catch (e) {
      console.error(`API Error ${endpoint}:`, e);
      throw e;
    }
  },

  getUsers: () => api.request('GET', '/users'),
  createUser: (name) => api.request('POST', '/users', { name }),
  createRoom: (name, createdBy) => api.request('POST', '/rooms', { name, created_by: createdBy }),
  joinRoom: (roomId, userId) => api.request('POST', `/rooms/${roomId}/join`, { user_id: userId }),
  sendMessage: (roomId, senderId, body) => api.request('POST', `/rooms/${roomId}/messages`, { sender_id: senderId, body }),
  pullInbox: (userId) => api.request('POST', `/inbox/${userId}/pull`, { max: 10 }),
  ackDelivery: (deliveryId, userId) => api.request('POST', `/deliveries/${deliveryId}/ack`, { user_id: userId }),
  getDebugState: () => api.request('GET', '/debug/state'),
};

// --- Logic ---

async function init() {
  await refreshUsers();
  await refreshDebugState();

  // Polling
  setInterval(tick, 2000);
}

async function tick() {
  if (!state.currentUser) return;

  // 1. Inbox (unless offline)
  if (!state.isOffline) {
    try {
      const deliveries = await api.pullInbox(state.currentUser.id);
      if (deliveries && deliveries.length > 0) {
        handleNewDeliveries(deliveries);
      }
    } catch (e) { /* ignore network/offline errs */ }
  }

  // 2. Debug State (always, to see the "Broker side")
  await refreshDebugState();
}

async function refreshUsers() {
  state.users = await api.getUsers();
  renderUserSelect();
}

async function refreshDebugState() {
  const debug = await api.getDebugState();
  state.debugState = debug;
  state.rooms = debug.rooms;
  renderRoomList();
  renderStats();
}

function handleNewDeliveries(deliveries) {
  let changed = false;
  deliveries.forEach(d => {
    // Deduplicate
    if (!state.inbox.find(existing => existing.id === d.id)) {
      state.inbox.push(d);

      console.log("Received delivery", d);
      changed = true;

      // Process Auto-Ack
      if (state.autoAck && !state.isOffline) {
        api.ackDelivery(d.id, state.currentUser.id).then(() => {
          d.state = 'Acked';
          renderInbox();
        });
      }
    }
  });

  if (changed) {
    renderInbox();
    updateChatHistoryFromInbox();
  }
}

function updateChatHistoryFromInbox() {
  state.inbox.forEach(d => {
    if (!state.chatHistory[d.room_id]) state.chatHistory[d.room_id] = [];
    const hist = state.chatHistory[d.room_id];

    // Check if already in history
    if (!hist.find(m => m.id === d.message_id)) {
      hist.push({
        id: d.message_id,
        sender_id: d.sender_id || "Unknown",
        body: d.message_body || "Loading...",
        timestamp: d.created_at,
        delivery_id: d.id
      });
    }
  });

  renderChatMessages();
}


// --- UI Rendering ---

function renderUserSelect() {
  const sel = document.getElementById('user-select');
  // Save selection
  const currentVal = sel.value;
  sel.innerHTML = '<option value="">ユーザー選択...</option>';
  state.users.forEach(u => {
    const opt = document.createElement('option');
    opt.value = u.id;
    opt.textContent = u.name;
    sel.appendChild(opt);
  });
  sel.value = currentVal;

  if (state.currentUser && !state.users.find(u => u.id === state.currentUser.id)) {
    state.currentUser = null;
    renderApp();
  }
}

function renderRoomList() {
  const list = document.getElementById('room-list');
  list.innerHTML = '';
  state.rooms.forEach(r => {
    const div = document.createElement('div');
    div.className = `room-item ${state.currentRoom && state.currentRoom.id === r.id ? 'active' : ''}`;
    div.textContent = `# ${r.name}`;
    div.onclick = () => selectRoom(r);
    list.appendChild(div);
  });
}

async function selectRoom(room) {
  state.currentRoom = room;
  renderRoomList();
  document.getElementById('current-room-header').textContent = `# ${room.name}`;
  document.getElementById('message-input').disabled = false;
  document.getElementById('btn-send').disabled = false;

  if (state.currentUser) {
    try {
      await api.joinRoom(room.id, state.currentUser.id);
    } catch (e) { console.log("Already joined or error", e); }
  }

  renderChatMessages();
}

function renderChatMessages() {
  const container = document.getElementById('messages-container');
  container.innerHTML = '';

  if (!state.currentRoom) return;

  const hist = state.chatHistory[state.currentRoom.id] || [];
  hist.sort((a, b) => new Date(a.timestamp) - new Date(b.timestamp));

  if (hist.length === 0) {
    container.innerHTML = '<div class="empty-state">メッセージはまだありません。</div>';
    return;
  }

  hist.forEach(m => {
    const dim = document.createElement('div');
    dim.className = `message ${m.sender_id === state.currentUser?.id ? 'own' : ''}`;
    dim.innerHTML = `
            <div class="message-meta">
                <span>${m.sender_id}</span>
                <span>${new Date(m.timestamp).toLocaleTimeString()}</span>
            </div>
            <div class="body">${m.body}</div>
        `;
    container.appendChild(dim);
  });

  container.scrollTop = container.scrollHeight;
}

function renderInbox() {
  const list = document.getElementById('inbox-list');
  document.getElementById('inbox-count').textContent = state.inbox.length;
  list.innerHTML = '';

  state.inbox.forEach(d => {
    const card = document.createElement('div');
    card.className = `delivery-card ${d.state.toLowerCase()}`;
    card.innerHTML = `
            <div class="delivery-meta">
                <span><strong>${d.state}</strong></span>
                <span>Wait: ${d.attempts}</span>
            </div>
            <div style="font-size:0.8em; color:#aaa; margin-bottom:4px">MsgID: ${d.message_id.substring(0, 8)}...</div>
            <div style="margin-bottom:4px">${d.message_body || 'Loading...'}</div>
            <div class="delivery-actions">
                 ${d.state === 'InFlight' || d.state === 'Pending' ? `<button onclick="doAck('${d.id}')" class="btn small">Ack</button>` : ''}
            </div>
        `;
    list.appendChild(card);
  });
}

function renderStats() {
  if (!state.debugState) return;
  document.getElementById('stat-deliveries').textContent = state.debugState.deliveries_count;
  document.getElementById('stat-messages').textContent = state.debugState.messages_count;

  const bars = document.getElementById('queue-bars');
  bars.innerHTML = '';
  if (state.debugState.queue_sizes) {
    Object.entries(state.debugState.queue_sizes).forEach(([user, size]) => {
      const row = document.createElement('div');
      row.className = 'queue-bar-item';
      const u = state.users.find(x => x.id === user);
      const name = u ? u.name : user.substring(0, 6);

      row.innerHTML = `
                <div class="queue-bar-label" title="${user}">${name}</div>
                <div class="progress-track">
                    <div class="progress-fill" style="width: ${Math.min(size * 10, 100)}%"></div>
                </div>
                <div>${size}</div>
             `;
      bars.appendChild(row);
    });
  }
}


// --- Event Handlers ---
document.getElementById('user-select').addEventListener('change', (e) => {
  const uid = e.target.value;
  state.currentUser = state.users.find(u => u.id === uid);
  state.inbox = [];
  renderApp();
});

document.getElementById('btn-create-user').addEventListener('click', () => {
  document.getElementById('modal-user').classList.remove('hidden');
});

document.getElementById('btn-confirm-user').addEventListener('click', async () => {
  const name = document.getElementById('new-user-name').value;
  if (name) {
    const u = await api.createUser(name);
    await refreshUsers();
    state.currentUser = u;
    document.getElementById('user-select').value = u.id;
    document.getElementById('modal-user').classList.add('hidden');
    renderApp();
  }
});
document.getElementById('btn-cancel-user').addEventListener('click', () => document.getElementById('modal-user').classList.add('hidden'));


document.getElementById('btn-create-room').addEventListener('click', () => {
  if (!state.currentUser) return alert("ユーザーを選択してください");
  document.getElementById('modal-room').classList.remove('hidden');
});

document.getElementById('btn-confirm-room').addEventListener('click', async () => {
  const name = document.getElementById('new-room-name').value;
  if (name && state.currentUser) {
    await api.createRoom(name, state.currentUser.id);
    await refreshDebugState();
    document.getElementById('modal-room').classList.add('hidden');
  }
});
document.getElementById('btn-cancel-room').addEventListener('click', () => document.getElementById('modal-room').classList.add('hidden'));


document.getElementById('btn-send').addEventListener('click', async () => {
  const txt = document.getElementById('message-input');
  const body = txt.value;
  if (body && state.currentUser && state.currentRoom) {
    await api.sendMessage(state.currentRoom.id, state.currentUser.id, body);
    txt.value = '';
  }
});

const statusIndicator = document.querySelector('.status-indicator');
statusIndicator.style.cursor = 'pointer';
statusIndicator.addEventListener('click', () => {
  state.isOffline = !state.isOffline;
  renderApp();
});

function renderApp() {
  const dot = document.querySelector('.dot');
  const txt = document.querySelector('.status-indicator');
  if (state.isOffline) {
    dot.style.background = 'gray';
    txt.innerHTML = '<span class="dot" style="background:gray"></span> オフライン (停止中)';
  } else {
    dot.style.background = 'var(--accent-green)';
    txt.innerHTML = '<span class="dot" style="background:var(--accent-green)"></span> オンライン';
  }

  renderRoomList();
  renderChatMessages();
  renderInbox();
}

window.doAck = (id) => {
  if (state.currentUser) {
    api.ackDelivery(id, state.currentUser.id).then(() => {
      state.inbox = state.inbox.filter(d => d.id !== id);
      renderInbox();
    });
  }
};

window.onload = init;
