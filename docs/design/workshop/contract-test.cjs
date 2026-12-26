const assert=require('node:assert/strict'),{spawnSync}=require('node:child_process'),path=require('node:path');
function cli(...args){
 const r=spawnSync(process.execPath,[path.join(__dirname,'out/zrig.cjs'),...args],{encoding:'utf8'});
 if(r.error)throw r.error;
 return r
}
const catalog=JSON.parse(cli('commands','--json').stdout);
assert.equal(catalog.schema,'zrig.commands/1');
for(const key of ['id','command'])assert.equal(new Set(catalog.commands.map(c=>c[key])).size,catalog.commands.length);
for(const name of ['stop','review','cancelcompact','status','runheld'])assert(catalog.commands.some(c=>c.command==='/'+name));
const invalid=cli('run','--scenario','29','--json');assert.equal(invalid.status,2);assert(!invalid.stdout&&invalid.stderr);
for(let i=1;i<=28;i++){
 const r=cli('run','--scenario',String(i),'--jsonl');
 assert.equal(r.stderr,'');
 const events=r.stdout.trim().split('\n').map(JSON.parse),last=events.pop();
 assert.equal(last.type,'result');assert.equal(last.exitCode,r.status);
 assert(events.length&&events.every((e,n)=>e.type==='event'&&e.simulation&&e.schema==='zrig.stream/1'&&e.ref===last.ref&&(!n||e.event.id>events[n-1].event.id)));
 const s=last.status;console.log(i,r.status,s.execution,s.outcome,s.verification);
 assert.equal(s.outcome==='Accepted',r.status===0);
 if(!r.status)assert.equal(s.verification,'Passed');
 if(i===28)assert.equal(r.status,6)
}
console.log(catalog.commands.length,'unique commands and 28 scenario streams passed')
