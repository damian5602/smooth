// Only send the base name and counters for non-private downloads.
const browserName = navigator.userAgent.includes("Edg/") ? "Edge" : "Chrome";
let port, timer, busy = false, pending = false;
const recent = new Map(), previous = new Map();

async function poll() {
  if (busy) { pending = true; return; }
  busy = true;
  clearTimeout(timer);
  try {
    const current = await chrome.downloads.search({state:"in_progress"});
    const now = Date.now(), active = [];
    for (const d of current) {
      if (d.incognito || d.paused || !d.filename) continue;
      const last = previous.get(d.id);
      const speed = last && now > last.time ? Math.max(0, Math.round((d.bytesReceived-last.done)*1000/(now-last.time))) : 0;
      const row = {id:d.id,name:d.filename.split(/[\\/]/).pop(),done:d.bytesReceived,total:Math.max(0,d.totalBytes),speed,time:now};
      previous.set(d.id,row);
      active.push(row);
    }
    for (const [id,last] of previous) {
      if (active.some(d=>d.id===id)) continue;
      const [d] = await chrome.downloads.search({id});
      if (d && !d.incognito && (d.state==="complete" || (d.state==="interrupted" && d.error!=="USER_CANCELED"))) {
        recent.set(id,{...last,end:d.state,time:now});
      }
      previous.delete(id);
    }
    for(const [id,d] of recent) if (now-d.time>12000) recent.delete(id);
    if (active.length || recent.size || port) {
      if(!port) {
        const p=port=chrome.runtime.connectNative("org.smooth.downloads");
        p.onDisconnect.addListener(()=>{void chrome.runtime.lastError;if(port===p)port=null;});
      }
      port.postMessage({browser:browserName,rows:[...active,...recent.values()].slice(0,64)});
      if(!active.length) {port.disconnect();port=null;}
    }
  } finally {
    busy=false;
    if(pending || previous.size) timer=setTimeout(poll,pending?100:750);
    pending=false;
  }
}
chrome.downloads.onCreated.addListener(()=>poll());
chrome.downloads.onChanged.addListener(()=>poll());
chrome.runtime.onStartup.addListener(()=>poll());
chrome.runtime.onInstalled.addListener(()=>poll());
poll();
