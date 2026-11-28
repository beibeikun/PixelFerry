// PixelFerry status-only Cordis plugin. No prompts, tool arguments or output leave DSH.
import { createConnection } from 'node:net';
import { readFileSync } from 'node:fs';
import { randomUUID } from 'node:crypto';
const connection = JSON.parse(readFileSync(new URL('./connection.json', import.meta.url), 'utf8'));
export const name = 'pixelferry-agent-status';
export const inject = ['agents', 'sessions'];
export function apply(ctx) {
  const instance = randomUUID();
  const started = Math.round(Date.now() - process.uptime() * 1000);
  let sequence = 0, disposed = false, queued = null, socket;
  const pending = new Map();
  const stateFor = id => { if (!pending.has(id)) pending.set(id, { approvals: new Set(), questions: new Set() }); return pending.get(id); };
  const consume = (session, event) => {
    const state = stateFor(session.id), data = event.data ?? {};
    if (event.type === 'approval/asked') state.approvals.add(data.id);
    if (event.type === 'approval/decided') state.approvals.delete(data.id);
    if (event.type === 'tool/call' && data.name === 'ask_user_question') state.questions.add(data.callId);
    if (event.type === 'tool/result') state.questions.delete(data.message?.toolCallId);
    if (event.type === 'turn/end') { state.approvals.clear(); state.questions.clear(); }
  };
  function snapshot() {
    if (!(ctx.agents?.store instanceof Map)) throw new Error('Unsupported DSH agent registry');
    const sessions = [];
    for (const agent of ctx.agents.store.values()) {
      const session = agent.session;
      if (!session || typeof session.id !== 'string') continue;
      if (!pending.has(session.id)) {
        // Only event kinds and IDs are inspected; message/tool bodies are ignored.
        for (let seq = Math.max(0, session.seq - 2048); seq < session.seq; seq++) {
          const event = session.eventAt(seq); if (event) consume(session, event);
        }
      }
      const state = stateFor(session.id);
      const blockingQuestions = ctx.get('userQuestions')?.waits?.get(agent)?.size ?? 0;
      const waiting = state.approvals.size > 0 || state.questions.size > 0 || blockingQuestions > 0;
      const running = agent.status === 'running';
      sessions.push({ id: session.id, ...(session.header.origin === 'subagent' && session.header.parentSession ? { parent: session.header.parentSession } : {}), state: waiting ? 'waiting' : running ? 'running' : agent.status === 'idle' ? 'idle' : 'unknown' });
    }
    return { version: 1, source: 'dsh', instance, pid: process.pid, started, sequence: ++sequence, timestamp: Date.now(), sessions: sessions.length > 512 ? [{id:'capacity',state:'unknown'}] : sessions };
  }
  function send() {
    if (disposed) return;
    try {
      const bytes = Buffer.from(JSON.stringify(snapshot()));
      if (bytes.length > 262144) return;
      const header = Buffer.alloc(4); header.writeUInt32LE(bytes.length);
      // One bounded connection per full snapshot. A missing PixelFerry never blocks DSH.
      socket?.destroy();
      socket = createConnection(connection.pipe);
      const current = socket;
      current.setTimeout(1500, () => current.destroy());
      current.on('error', () => current.destroy());
      current.on('data', () => current.destroy());
      current.on('connect', () => current.write(Buffer.concat([header, bytes])));
    } catch { /* Unsupported host remains visibly disconnected in PixelFerry. */ }
  }
  function changed() { if (queued === null) queued = setTimeout(() => { queued = null; send(); }, 50); }
  ctx.on('agent/status', changed, { global: true });
  ctx.on('agent/created', changed, { global: true });
  ctx.on('agent/disposed', changed, { global: true });
  ctx.on('session/event', (session, event) => {
    const state = stateFor(session.id), before = state.approvals.size + state.questions.size;
    consume(session, event);
    if (before !== state.approvals.size + state.questions.size || event.type === 'turn/start' || event.type === 'turn/end') changed();
  }, { global: true });
  ctx.effect(() => { const timer = setInterval(send, 2000); timer.unref?.(); send(); return () => { disposed = true; clearInterval(timer); clearTimeout(queued); socket?.destroy(); pending.clear(); }; });
}
export default { name, inject, apply };
