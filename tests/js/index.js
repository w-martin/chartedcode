// The front page: the totals, and tabs that load each page the first time it is chosen.
(async()=>{
const wait=ms=>new Promise(r=>setTimeout(r,ms));
const tab=v=>document.querySelector(`nav button[data-view="${v}"]`);
const snap=label=>log.push({label,frames:window.__index.frames,selected:[...document.querySelectorAll('nav button')].filter(b=>b.getAttribute('aria-selected')==='true').map(b=>b.dataset.view),
 visible:[...document.querySelectorAll('iframe')].filter(f=>!f.classList.contains('hidden')).map(f=>f.getAttribute('src')),hash:location.hash,totals:document.getElementById('totals').textContent});
const log=[];
await wait(500);snap('start');
tab('api').click();await wait(300);snap('api');
tab('flow').click();await wait(300);snap('flow');
tab('deps').click();await wait(300);snap('back');
const pre=document.createElement('pre');pre.id='log';pre.textContent=JSON.stringify(log);document.body.appendChild(pre);
})();
