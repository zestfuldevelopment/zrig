// Shared workshop format. Simulated records only. No filesystem access.
const pfSafe=x=>kbSecret(String(x))?'[redacted]':flatText(String(x)).slice(0,140);
const pfCSV='src/report/csv.rs';
const pfPatch=['@@ 68  write_record','  69   for row in rows {','  70       let field = &row.name;','− 71       writer.write(field)?;','+ 71       let escaped = quote_csv(field);','+ 72       writer.write(&escaped)?;','  73   }'];
function pfNew(v,t){
 return {schema:'zestful.evidence/1',simulation:true,ref:'zrig://session/'+(v.pfIdentity||'local')+'-'+v.id+'/task/'+t.id,task:t.id,objective:pfSafe(t.name||v.title),outcome:'Unrecorded',check:'Unverified',coverage:'Unknown',sandbox:'Unknown',events:[],files:[],effects:[],children:[],points:[],issues:[],cents:null,tokens:null,version:0}
}
function pfLog(r,type,name,result,more={}){
 const id=r.events.length+1;
 const e={id,ref:r.ref+'/event/'+id,time:new Date(r.fixtureTime==null?Date.now():r.fixtureTime+id*3000).toISOString(),actor:'Main',type,name:pfSafe(name),result:pfSafe(result),...more};
 r.events.push(e);return e
}
function pfPoint(r,label){
 const id=r.points.length+1;
 const e=pfLog(r,'Recovery',label,'Snapshot '+id);
 r.points.unshift({id,label:e.name,version:r.version,files:r.files.slice(),event:e.id,time:e.time})
}
function pfEdit(r){
 if(r.files.length)return;
 pfPoint(r,'Before first edit');r.version++;
 const e=pfLog(r,'Mutation',pfCSV,'+2 −1');
 r.files=[{path:pfCSV,patch:pfPatch,event:e.id,actor:e.actor,time:e.time,baseline:'Task start · existing edits preserved'}]
}
function pfObserve(v,e){
 const r=v.proofs?.[v.cx?.id];if(!r||r.expired)return;
 r.sandbox=e.sandbox;
 pfLog(r,'Policy',e.action+' · '+e.resource,e.result,{actor:pfSafe(e.actor),policy:pfSafe(e.policy),reason:pfSafe(e.reason),mode:e.mode,sandbox:e.sandbox,time:e.time,via:e.via});
 if(e.result==='Denied')r.issues.push('Denied · '+pfSafe(e.resource))
}
function pfStart(s,v,t){
 v.pfIdentity=s.identity;const j=v.job;j.taskId=t.id;const r=(v.proofs??={})[t.id]??=pfNew(v,t);
 r.sandbox=cageLevels[cageStatus(v)];r.coverage='Workshop tools';r.outcome='Running';r.start=Date.now();r.check='Unverified';r.cents=(r.cents||0)+1;
 pfLog(r,'Task',r.objective,'Running',{actor:pfSafe(s.identity),sandbox:r.sandbox,mode:permissions[v.permission||0]});
 pfLog(r,'Routing',j.routed||options[choice(s)].name,rtProfile(v),{cents:1})
}
function pfFinish(s,v,j){
 const r=v.proofs?.[j.taskId];if(!r)return;
 r.seconds=(r.seconds||0)+Math.round(j.clock/8);delete r.start;
 r.outcome=j.state==='stopped'?'Stopped':/denied|blocked/i.test(j.final)?'Blocked':'Completed';
 if(r.outcome!=='Stopped')r.cents+=7;
 if(j.clock>=36&&r.outcome==='Completed'){
  r.check=s.halts[0]?'Unverified':j.fail?'Failed':'Checks passed';
  pfLog(r,'Verification','Export suite',s.halts[0]?'Stopped':j.fail?'23 passed · 1 failed':'24 passed',{actor:'Tester',source:'Existing tests',version:r.version});
  if(j.fail)r.issues.push('Test failed · csv_quoted_name')
 }
 pfLog(r,'Outcome',r.outcome,r.check,{cents:r.outcome==='Stopped'?0:7});
 if(r.files.length)pfPoint(r,'Turn '+j.turn+' complete')
}
function pfFixture(v,n){
 const i=Number(n),r=pfNew(v,{id:1,name:'Fix quoting in CSV exports'});
 Object.assign(r,{scenario:i,fixtureTime:Date.now()-94000,coverage:'Workshop tools',sandbox:i===6?'Unrestricted':'Enforced',outcome:'Completed',check:'Checks passed',seconds:94,cents:18,tokens:8400,limit:50});
 pfLog(r,'Task',r.objective,'Started',{sandbox:r.sandbox,authority:'Project policy',agent:'rig-build'});
 pfLog(r,'Routing','Gemini · implementation','Project default',{fallback:false});
 pfLog(r,'Explore','zexplore refs write_record','46 matches');
 pfLog(r,'Policy','Read · '+pfCSV,'Allowed',{policy:'Repository read'});
 if(i===1){delete r.fixtureTime;Object.assign(r,{step:0,outcome:'Running',check:'Unverified',seconds:0,cents:1,tokens:350});return r}
 if(i===5){
  pfLog(r,'Policy','Network · registry','Denied',{policy:'Network off',reason:'Dependency unavailable'});
  r.outcome='Blocked';r.check='Unverified';r.issues.push('Dependency fetch denied');r.cents=2
 }else{
  pfLog(r,'Policy','Edit · '+pfCSV,'Allowed',{policy:'Project · workspace write'});pfLog(r,'Dispatch','Edit · '+pfCSV,'Started');pfEdit(r);
  if(i===3){pfLog(r,'Verification','csv_quoted_name','Failed',{cents:4});pfLog(r,'Repair','Correct quoting order','Retry 1 of 2',{cents:3});r.version++}
  if(i===4||i===9){
   for(const [actor,result,cents] of [['Tester','24 passed',3],['Reviewer',i===4?'Rejected · missing CRLF case':'Accepted',5]]){
    const e=pfLog(r,'Delegation',actor,result,{actor,cents,authority:'Read only',limit:8});
    r.children.push({actor,result,cents,event:e.id,ref:e.ref,authority:e.authority,limit:e.limit})
   }
   r.check=i===4?'Failed':'Acceptance verified';if(i===4)r.issues.push('Review rejected · CRLF case missing')
  }
  if(i===7||i===8){
   for(let k=1;k<=5;k++)pfLog(r,'Retry','cargo test csv_quoted_name','Failed',{attempt:k,cents:5});
   r.outcome=i===7?'Budget exhausted':'Stopped';r.cents=i===7?50:30;r.check='Failed';r.issues.push(i===7?'Budget exhausted · 50¢ of 50¢':'5 identical failures · retry limit')
  }
  if(i===10){r.overlap=true;r.issues.push('Overlapping edits · ownership unclear');pfLog(r,'External','Concurrent write',pfCSV)}
  if(i===11){r.effects=['Pushed fix/export','Opened PR #82'];r.effects.forEach(x=>pfLog(r,'External',x,'Recorded'))}
  if(i===12){r.coverage='Incomplete';r.outcome='Partial';r.issues.push('Capture interrupted · outcome unknown')}
  if([2,12].includes(i))r.check='Unverified';
  if(i===10)r.check='Stale';
  if(['Checks passed','Acceptance verified'].includes(r.check)||i===4)pfLog(r,'Verification','Export suite','24 passed',{source:'Existing tests',version:r.version});
  if(![10,12].includes(i))pfPoint(r,'Task boundary')
 }
 if(i===13){r.expired=true;r.coverage='Summary only';r.issues.push('Details and snapshots expired');r.events=[];r.files=[];r.points=[]}
 else pfLog(r,'Outcome',r.outcome,r.check);
 delete r.fixtureTime;
 if(i===14)pfRestore(r,r.points.at(-1));
 return r
}
function pfRestore(r,p){
 if(!p||r.overlap||r.expired||r.outcome==='Running'||r.coverage==='Incomplete'||!r.points.includes(p))return false;
 pfPoint(r,'Before restoration');r.files=p.files.slice();r.version=p.version;r.check='Stale';
 pfLog(r,'Recovery','Restored snapshot '+p.id,'Checks stale',{actor:'Operator',reason:'Selected recovery point',remaining:r.effects.slice(),files:r.files.map(x=>x.path)});return true
}
function pfTick(s){
 if(!s.pfLive)return;s.pfLive=false;
 for(const v of s.list)for(const r of Object.values(v.proofs||{})){
  if(r.step==null)continue;
  s.pfLive=true;if(++r.step%8)continue;
  r.seconds++;r.cents++;r.tokens+=410;
  if(r.step===24){pfLog(r,'Dispatch','Edit · '+pfCSV,'Started');pfEdit(r)}
  if(r.step===56)pfLog(r,'Verification','Export suite','Running');
  if(r.step===120){r.outcome='Completed';r.check='Checks passed';pfLog(r,'Verification','Export suite','24 passed',{version:r.version});pfPoint(r,'Task boundary');pfLog(r,'Outcome',r.outcome,r.check);delete r.step}
 }
}
function pfRead(r,level='summary',after=0,filter={}){
 const {schema,simulation,ref,outcome,check,issues,coverage}=r;
 const out={schema,simulation,ref,outcome,check,issues,coverage,cursor:r.events.length,status:rigStatus(r)};
 if(level==='status')return out;
 Object.assign(out,{objective:r.objective,sandbox:r.sandbox,cents:r.cents,tokens:r.tokens,seconds:r.seconds,files:r.expired?null:r.files.length,effects:r.effects,checkpoints:r.points.length});
 if(r.execution)out.execution=r.execution;
 if(level==='summary')return out;
 const rows=r.events.filter(e=>e.id>after&&Object.entries(filter).every(([k,val])=>e[k]===val));
 out.events=level==='detail'?rows.slice(0,10):rows;
 out.cursor=out.events.at(-1)?.id??after;
 if(level==='full')Object.assign(out,{artifacts:r.files,children:r.children,snapshots:r.points.map(({files,...p})=>({...p,paths:files.map(f=>f.path)}))});
 return out
}
function pfConsistent(r){
 return r.events.length>0&&r.events.every((e,i)=>e.id===i+1&&e.ref===r.ref+'/event/'+e.id)&&[...r.files,...r.points,...r.children].every(x=>Number.isInteger(x.event)&&!!r.events[x.event-1])
}
