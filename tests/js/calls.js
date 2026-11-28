// The flow page: entry points, the packages each reaches and in what order, and the configuration they get.
(async()=>{
const wait=ms=>new Promise(r=>setTimeout(r,ms));
const $=id=>document.getElementById(id);
const ready=async()=>{await wait(50);for(let i=0;i<200&&!document.body.dataset.ready;i++)await wait(100)};
const snap=label=>{const s=window.__flow.state;log.push({label,entry:s.entry,depth:s.depth,nodes:s.nodes,order:s.order,side:$('side').innerText,hash:location.hash})};
const pick=async id=>{delete document.body.dataset.ready;await window.__flow.pick(id);await ready()};
const log=[];
await ready();
log.push({label:'list',entries:[...document.querySelectorAll('#list button')].map(b=>b.textContent),groups:[...document.querySelectorAll('#list h3')].map(h=>h.textContent)});
snap('start');
await pick('route:GET /v1/orders/{order_id}');snap('route');
delete document.body.dataset.ready;$('k-config').checked=false;$('k-config').dispatchEvent(new Event('change'));await ready();snap('no config');
delete document.body.dataset.ready;$('k-config').checked=true;$('depth').value='3';$('depth').dispatchEvent(new Event('change'));await ready();snap('modules');
document.querySelector('#g g[data-id="p:shop.core.db"]').dispatchEvent(new MouseEvent('click',{bubbles:true}));await wait(100);snap('package');
await pick('*');snap('everything');
const pre=document.createElement('pre');pre.id='log';pre.textContent=JSON.stringify(log);document.body.appendChild(pre);
})();
