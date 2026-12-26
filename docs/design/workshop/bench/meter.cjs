const fs=require('node:fs');
const fields=['cacheRead','cacheWrite','freshInput','output'];
function digest(kind,log,path){
 if(kind!=='test')return log;
 const lines=log.split('\n'),failures=lines.filter(l=>/^FAIL /.test(l)),passed=lines.filter(l=>/^PASS /.test(l)).length;
 if(!passed&&!failures.length)return log;
 return [passed+' passed · '+failures.length+' failed',...failures,'Full log: '+path].join('\n')
}
const median=values=>{const a=[...values].sort((a,b)=>a-b);return a.length?(a[Math.floor((a.length-1)/2)]+a[Math.floor(a.length/2)])/2:null};
function score(tasks){
 const totals=Object.fromEntries(fields.map(k=>[k,0]));
 let cost=0,accepted=0,calls=0;
 const ids=new Set(),turns=[];
 for(const task of tasks){
  if(!task.id||ids.has(task.id)||typeof task.accepted!=='boolean'||!Array.isArray(task.calls)||!task.calls.length)throw Error('Missing calls, invalid acceptance or repeated task');
  ids.add(task.id);accepted+=+task.accepted;
  const seen=new Set(),rounds=new Set();
  for(const c of task.calls){
   if(!c.model||!c.call||seen.has(c.call)||!Number.isSafeInteger(c.turn)||c.turn<1||!Number.isFinite(c.usd)||c.usd<0)throw Error('Missing model, unique call ID, positive turn or actual USD');
   seen.add(c.call);rounds.add(c.turn);cost+=c.usd;calls++;
   for(const f of fields){if(!Number.isSafeInteger(c[f])||c[f]<0)throw Error('Missing or invalid '+f);totals[f]+=c[f]}
  }
  turns.push(rounds.size)
 }
 const rounded=n=>+n.toFixed(8);
 return {tasks:tasks.length,accepted,calls,medianTurns:median(turns),...totals,totalUSD:rounded(cost),usdPerAccepted:accepted?rounded(cost/accepted):null}
}
if(require.main===module){
 const data=JSON.parse(fs.readFileSync(0,'utf8'));if(!Array.isArray(data)||!data.length)throw Error('Supply one JSON array of completed task records');
 console.log(JSON.stringify(score(data),null,2))
}
module.exports={score,digest}
