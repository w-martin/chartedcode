// The API page: the routes table, its filters, and a route's details.
(async()=>{
const wait=ms=>new Promise(r=>setTimeout(r,ms));
const $=id=>document.getElementById(id);
const rows=()=>[...document.querySelectorAll('#routes tbody tr.route')].map(t=>[...t.children].map(c=>c.innerText.trim()));
const log={};
await wait(300);
log.start=rows();
log.outbound=[...document.querySelectorAll('#outbound tbody tr')].map(t=>[...t.children].map(c=>c.innerText.trim()));
$('filter').value='cart';$('filter').dispatchEvent(new Event('input'));log.filtered=rows();
$('filter').value='';$('filter').dispatchEvent(new Event('input'));
$('framework').value='grpc';$('framework').dispatchEvent(new Event('change'));log.grpc=rows();
$('framework').value='';$('framework').dispatchEvent(new Event('change'));
document.querySelectorAll('#routes tbody tr.route')[2].click();await wait(100);
log.detail=(document.querySelector('td.detail')||{}).innerText||null;
const pre=document.createElement('pre');pre.id='log';pre.textContent=JSON.stringify(log);document.body.appendChild(pre);
})();
