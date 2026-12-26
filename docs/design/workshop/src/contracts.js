// Public status projection for the workshop. Keep independent of UI focus.
function rigStatus(r={},v={},s={}){
 r??={};
 const phase=r.outcome||v.ex?.phase||v.status||'Ready',check=r.check||'Unverified';
 const activity=['Recovering','Verifying','Waiting'].includes(phase)?phase:phase==='Running'?'Executing':'Idle';
 const execution=['Blocked','Budget exhausted'].includes(phase)?'Blocked':
  ['Stopped','Paused'].includes(phase)?phase:
  ['Completed','Failed','Partial','Accepted'].includes(phase)?'Finished':
  activity!=='Idle'?'Running':'Ready';
 const verification=/^Failed|Rejected/.test(check)?'Failed':check==='Stale'?'Stale':/passed|acceptance verified|independently reviewed/i.test(check)?'Passed':check==='Unavailable'?'Unavailable':execution==='Running'?'Pending':'Unverified';
 const outcome=execution==='Stopped'?'Cancelled':phase==='Partial'?'Partial':execution!=='Finished'?'Pending':
  phase==='Failed'||verification==='Failed'?'Failed':check==='Acceptance verified'&&r.coverage!=='Incomplete'?'Accepted':'Unverified';
 const needs=s.waiting||v.job?.request||(['approve','ask','blocked'].includes(s.overlay)?s.overlay:null);
 const attention=needs==='approve'?'Approval':needs==='ask'?'Question':v.ex?.request||needs==='blocked'||execution==='Blocked'?'Intervention':'None';
 const sandbox=r.sandbox||('cage' in v?cageLevels[cageStatus(v)]:'Unknown');
 return {execution,activity,attention,outcome,verification,protection:({Enforcing:'Enforced',Unrestricted:'Disabled'})[sandbox]||sandbox}
}
function rigExit(status){
 if(status.execution==='Blocked'||status.execution==='Paused')return 3;
 return ({Accepted:0,Failed:1,Cancelled:4,Partial:5,Unverified:6})[status.outcome]??1
}
// Additional named controls use the existing controller, including policy gates.
const operatorActions={
 review:['View pending decision','Inspect without granting access','Tab',s=>s.waiting||current(s).ex?.request||current(s).ext?.pending],
 editqueue:['Queued instruction editor','Move the next instruction into the composer','editQueue',s=>current(s).queue.length],
 runheld:['Start held queue','Dispatch the next held instruction','runHeld',s=>current(s).held&&current(s).queue.length],
 cancelcompact:['Withdraw pending compaction','Keep current context','cancelCompact',s=>current(s).cxPending],
 undotask:['Undo empty task boundary','Restore the previous context','undoBoundary',s=>{const v=current(s);return v.taskAt===v.turns.length&&(v.undo||v.cx&&cxTask(v).prior&&!cxTask(v).turns.length)}],
 savepoint:['Store recovery point','Save the active execution locally','savePoint',s=>current(s).ex?.record],
 continue:['Open last conversation','Continue the previous conversation','continueDemo',s=>s.list.some(v=>v.turns.length)],
 attachments:['View attachments','Inspect or remove draft snapshots','attachments',s=>current(s).files?.length],
 timeline:['View execution activity','Inspect execution events','executionTimeline',s=>current(s).ex?.record],
 copyoutput:['Copy command output','Copy the current command log','copyLog',s=>commandRows(s).length]
};
function operatorRun(s,id,key){
 const [, ,action,available]=operatorActions[id];
 if(!available(s)){s.notice='Unavailable here · '+operatorActions[id][0];return}
 if(action==='savePoint'){const v=current(s);lcSave(s,v,true);s.notice=lcState(v).saved;return}
 if(action==='executionTimeline'){exOpen(s);exSub(s,'Timeline');return}
 if(action==='copyLog'){s.copyLog=commandRows(s)[s.agent]?.lines?.join('\n')||commandRows(s)[0].lines.join('\n');return}
 key(action)
}
function rigCatalog(s){
 return commands({...s,term:'',slash:false}).map(([label,id,shortcut])=>({
  id,command:'/'+slashName(id),label,shortcut:shortcut||null,arguments:argumentProviders[id]?.label||null
 }))
}
