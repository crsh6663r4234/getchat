// Run against a fresh loopback test server. Reports counters only.
import http from 'node:http';
import { spawn } from 'node:child_process';
import { readFile, mkdtemp, writeFile, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const port = Number(process.argv[2]);
if (!(port > 0 && port <= 65535)) throw Error('Test sunucusunun yerel portu gerekli.');
const moduleText = await readFile(new URL('../crates/desktop/ui/call.js', import.meta.url));
const page = `<!DOCTYPE html><body><script type="module">
import {createCallMedia,readCallLevels} from '/call.js';
const peers=[]; const RealPeer=RTCPeerConnection;
const tcpOnly=${process.argv.includes("--tcp")};
window.RTCPeerConnection=class extends RealPeer {
 constructor(...a){super(...a);peers.push(this)}
 setRemoteDescription(desc){
   desc={...desc,sdp:desc.sdp.split('\u005cr\u005cn').filter(line=>!(line.startsWith('a=candidate:')&&line.toLowerCase().includes(tcpOnly?' udp ':' tcp '))).join('\u005cr\u005cn')};
   return super.setRemoteDescription(desc);
 }
};
const base='http://127.0.0.1:${port}';
async function login(name){
 const response=await fetch(base+'/api/register',{method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify({name})});
 if(!response.ok) throw Error('register '+response.status);
 const {token,user}=await response.json(), ws=new WebSocket(base.replace('http:','ws:')+'/ws');
 const events=[];
 const send=obj=>ws.send(JSON.stringify(obj)); ws.onopen=()=>send({type:'auth',token});
 const media=createCallMedia(send,()=>{},String,async source=>{
   if(window.__TAURI_INTERNALS__)await window.__TAURI_INTERNALS__.invoke('authorize_capture',{source});
   return true;
 });
 ws.onmessage=e=>{
   const event=JSON.parse(e.data);
   events.push(event);
   if(event.type==='callUpdated') void media.update(event.convoId,event.call,user.id,2);
   if(event.type==='callAnswer') void media.answer(event);
   if(['callSubscriptionOffer','callSubscriptionReady','callSubscriptionFailed'].includes(event.type)) void media.subscription(event);
 };
 async function next(type){for(let i=0;i<300;i++){const index=events.findIndex(e=>e.type===type||e.type==='error');if(index>=0){const [e]=events.splice(index,1);if(e.type==='error')throw Error('server rejected '+type);return e}await new Promise(r=>setTimeout(r,50))}throw Error('timeout '+type)}
 await next('init');return {send,next,user,media};
}
async function run(){
 if(window.__TAURI_INTERNALS__){
   if(location.origin!=='http://tauri.localhost')throw Error('unexpected WebView2 origin');
   let capture;
   try {capture=await navigator.mediaDevices.getUserMedia({audio:true})}
   catch(error){if(error.name!=='NotAllowedError') throw error}
   if(capture){capture.getTracks().forEach(t=>t.stop());throw Error('microphone opened before consent')}
 }
 const suffix=Math.random().toString(36).slice(2,8), a=await login('Ayse'+suffix), b=await login('Bora'+suffix);
 a.send({type:'friendRequest',name:b.user.name});await b.next('friendUpdate');b.send({type:'friendRespond',userId:a.user.id,accept:true});await b.next('friendUpdate');
 a.send({type:'openDm',userId:b.user.id});const id=(await a.next('convoUpdated')).convo.id;
 a.media.request(id);a.send({type:'callStart',convoId:id});const call=(await a.next('callUpdated')).call;
 await a.next('callAnswer');
 await b.next('callRing');b.media.request(id);b.send({type:'callAccept',convoId:id,callId:call.id});
 let joined;do {joined=(await b.next('callUpdated')).call}while(joined.participants.length<2);
 await b.next('callAnswer');
 for(let i=0;i<100&&!peers.every(p=>p.connectionState==='connected');i++)await new Promise(r=>setTimeout(r,100));
 if(tcpOnly)await new Promise(r=>setTimeout(r,1200));
 await a.media.toggleVideo(id,'camera');
 // Exercise the screen sender without exposing the developer's desktop.
 const canvas=document.createElement('canvas');canvas.width=320;canvas.height=180;
 const pen=canvas.getContext('2d');let tick=0;
 const paint=setInterval(()=>{pen.fillStyle=++tick%2?'red':'blue';pen.fillRect(0,0,320,180)},100);
 navigator.mediaDevices.getDisplayMedia=async()=>canvas.captureStream(10);
 await a.media.toggleVideo(id,'screen');
 let last;
 for(let i=0;i<30;i++){
   await new Promise(r=>setTimeout(r,500));const counts=[];
   for(const p of peers){const s=await p.getStats();let samples=0,lost=0;const frames=[];
     for(const x of s.values())if(x.type==='inbound-rtp'){samples+=x.totalSamplesReceived||0;if(x.kind==='video')frames.push(x.framesDecoded||0);lost+=x.packetsLost||0}
     counts.push({samples,frames,lost,protocol:readCallLevels(s).protocol,state:p.connectionState,directions:p.getTransceivers().map(t=>t.mid+'/'+t.currentDirection),sent:[...s.values()].filter(x=>x.type==='outbound-rtp').map(x=>x.packetsSent)});
   }
   const expected=tcpOnly?1:2;
   last={counts,visible:document.querySelectorAll('.call-video-stage video').length};
   if(counts.length===2&&counts.every(x=>x.samples>0&&x.lost===0&&x.protocol===(tcpOnly?'tcp':'udp'))&&counts[1].frames.filter(n=>n>2).length===expected&&document.querySelectorAll('.call-video-stage video').length===expected){
     const captures=peers.flatMap(p=>p.getSenders().map(s=>s.track).filter(Boolean));
     await a.media.toggleVideo(id,'screen');
     for(let j=0;j<50&&document.querySelectorAll('.call-video-stage video').length!==expected-1;j++)await new Promise(r=>setTimeout(r,100));
     if(document.querySelectorAll('.call-video-stage video').length!==expected-1)throw Error('stopped screen still visible');
     clearInterval(paint);
     for(const client of [a,b])client.send({type:'callLeave',convoId:id,callId:call.id});
     for(let j=0;j<50&&!peers.every(p=>p.connectionState==='closed');j++)await new Promise(r=>setTimeout(r,100));
     if(peers.some(p=>p.connectionState!=='closed')||captures.some(t=>t.readyState!=='ended')||document.querySelector('.call-video-stage, audio'))throw Error('call media remained after leaving');
     return counts;
   }
 }
 throw Error('media verification failed '+JSON.stringify(last));
}
try{await fetch('/result',{method:'POST',body:JSON.stringify(await run())})}catch(e){await fetch('/result',{method:'POST',body:JSON.stringify({error:e.message})})}
</script>`;
let finish;
const result = new Promise(resolve => {finish=resolve;});
const server = http.createServer(async(req,res)=>{
  if(req.headers.origin==='http://tauri.localhost')res.setHeader('Access-Control-Allow-Origin',req.headers.origin);
  if(req.url==='/result' && req.method==='POST'){let body='';for await(const chunk of req) body+=chunk;res.end();finish(JSON.parse(body));return;}
  if(req.url==='/call.js'){res.setHeader('Content-Type','text/javascript');res.end(moduleText);return;}
  res.setHeader('Content-Type','text/html');res.end(page);
});
await new Promise(resolve=>server.listen(0,'127.0.0.1',resolve));
const profile=await mkdtemp(join(tmpdir(),'muhabbet-probe-'));
const url='http://127.0.0.1:'+server.address().port;
const webview=process.argv.includes('--webview2');
let executable,args;
if(webview){
 executable=process.env.MUHABBET_WEBVIEW_PROBE||fileURLToPath(new URL('../target/debug/examples/call_webview_probe.exe',import.meta.url));
 const script=page.split('<script type="module">')[1].split('</script>')[0].replaceAll("fetch('/result'","fetch('"+url+"/result'");
 await writeFile(join(profile,'probe.js'),script);
 args=[profile];
}else{
 executable=process.env.CHROME_PATH||'C:/Program Files/Google/Chrome/Application/chrome.exe';
 args=['--headless=new','--disable-background-networking','--disable-sync','--no-first-run','--use-fake-device-for-media-stream','--use-fake-ui-for-media-stream','--allow-loopback-in-peer-connection','--autoplay-policy=no-user-gesture-required','--user-data-dir='+profile,url];
}
const chrome=spawn(executable,args,{windowsHide:true,stdio:'ignore'});
const closed=new Promise(resolve=>chrome.once('close',resolve));
chrome.once('error',()=>finish({error:'Test tarayıcısı başlatılamadı'}));
chrome.once('exit',code=>finish({error:'Test tarayıcısı sonuç vermeden kapandı ('+code+')'}));
const timer=setTimeout(()=>finish({error:'probe timed out'}),75000);
try{const value=await result;console.log(JSON.stringify(value));if(value.error)process.exitCode=1;}
finally{
 clearTimeout(timer);chrome.kill();server.closeAllConnections();server.close();await closed;
 if(dirname(resolve(profile))===resolve(tmpdir()))await rm(profile,{recursive:true,force:true,maxRetries:8,retryDelay:300}).catch(()=>console.warn('Geçici test profili kullanımda.'));
}
