// Run with Node 22+: node scripts/test-agent-plugin.mjs
import assert from 'node:assert/strict';
import { mkdtempSync, writeFileSync, readFileSync, unlinkSync, rmdirSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { pathToFileURL } from 'node:url';
import { createServer } from 'node:net';
import { randomUUID } from 'node:crypto';
const directory=mkdtempSync(join(tmpdir(),'pixelferry-agent-plugin-'));
const pipe=process.platform==='win32'?`\\\\.\\pipe\\PixelFerry-PluginTest-${randomUUID()}`:join(directory,'socket');
const frames=[];const listeners=new Map();let cleanup;
const server=createServer(socket=>{let bytes=Buffer.alloc(0);socket.on('data',chunk=>{bytes=Buffer.concat([bytes,chunk]);if(bytes.length>=4&&bytes.length>=4+bytes.readUInt32LE(0)){frames.push(JSON.parse(bytes.subarray(4,4+bytes.readUInt32LE(0))));}});});
await new Promise((resolve,reject)=>server.listen(pipe,resolve).on('error',reject));
const wait=async(predicate)=>{const deadline=Date.now()+3000;while(!predicate()){assert(Date.now()<deadline,'status event timed out');await new Promise(r=>setTimeout(r,15));}};
try {
 writeFileSync(join(directory,'connection.json'),JSON.stringify({root:directory,pipe}));
 writeFileSync(join(directory,'bridge.mjs'),readFileSync(new URL('../resources/integrations/dsh-status.mjs',import.meta.url)));
 const {apply}=await import(pathToFileURL(join(directory,'bridge.mjs')));
 const make=(id,parent)=>({id,header:{origin:parent?'subagent':'user',...(parent?{parentSession:parent}:{})},seq:0,eventAt:()=>undefined});
 const root={session:make('root'),status:'running'};const child={session:make('child','root'),status:'running'};
 const ctx={agents:{store:new Map([['root',root],['child',child]])},get:()=>undefined,on:(event,handler)=>{listeners.set(event,handler);},effect:fn=>{cleanup=fn();}};
 apply(ctx);await wait(()=>frames.length>0);assert.equal(frames.at(-1).sessions[1].parent,'root');
 const event=(type,data={})=>listeners.get('session/event')(root.session,{type,data});
 event('approval/asked',{id:'approval',reason:'PRIVATE REASON'});await wait(()=>frames.at(-1).sessions[0].state==='waiting');
 event('approval/decided',{id:'approval'});await wait(()=>frames.at(-1).sessions[0].state==='running');
 event('tool/call',{name:'ask_user_question',callId:'question',arguments:'PRIVATE QUESTION'});await wait(()=>frames.at(-1).sessions[0].state==='waiting');
 event('tool/result',{message:{toolCallId:'question',content:'PRIVATE ANSWER'}});await wait(()=>frames.at(-1).sessions[0].state==='running');
 root.status='idle';child.status='idle';listeners.get('agent/status')();await wait(()=>frames.at(-1).sessions[0].state==='idle');
 const count=frames.length;await wait(()=>frames.length>count);assert(frames.at(-1).sequence>frames[0].sequence);
 assert(!JSON.stringify(frames).includes('PRIVATE'));
 cleanup();const final=frames.length;await new Promise(r=>setTimeout(r,2100));assert.equal(frames.length,final);
 console.log('PASS: DSH plugin full snapshots, subagent links, approval/input waits, recovery, heartbeat, disposal and metadata-only payloads.');
} finally {cleanup?.();await new Promise(resolve=>server.close(resolve));for(const name of ['connection.json','bridge.mjs'])unlinkSync(join(directory,name));rmdirSync(directory);}
