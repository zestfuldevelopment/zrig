// Workshop only. All identities and authentication outcomes are fixtures.
const obQR=["                                 ", "                                 ", "    █▀▀▀▀▀█ ▄▄▀█▄███  █▀▀▀▀▀█    ", "    █ ███ █ ▀▄ ▄▀ ▄ ▀ █ ███ █    ", "    █ ▀▀▀ █ █▀▄▀▄▀ █▀ █ ▀▀▀ █    ", "    ▀▀▀▀▀▀▀ █ █▄▀ ▀ ▀ ▀▀▀▀▀▀▀    ", "    ▀▀▄█▄▄▀█▄▄  ██▀▀▀ █▀▀ ▀▀▄    ", "    ▀▄█▀  ▀▀▄▄▄▄██▀▄█   █  ▀▀    ", "    ▀ ▀ █▄▀▄▀▄▀ ▄█  ▀██▄ █▄▀█    ", "    ▀▄▄▀▄ ▀▄▄█▄█▄▄▀▄█▀▀▀█ ▀▄▀    ", "    ▀▀ ▀▀▀▀▀█▄▄▄█ ▄██▀▀▀██▀ ▄    ", "    █▀▀▀▀▀█ ▀▄█▄█ █▀█ ▀ ██▄██    ", "    █ ███ █ ▄▄ ▀██▀▄▀▀▀███▄      ", "    █ ▀▀▀ █ ▄▄█▄▄█▄ ▄▄▄▀▀▄▀ ▀    ", "    ▀▀▀▀▀▀▀ ▀▀▀▀▀▀▀▀▀▀▀▀   ▀▀    ", "                                 ", "                                 "];
const obCommands={login:'Connect an account',logout:'Disconnect an account',accounts:'Accounts',trust:'Repository trust',doctor:'Run diagnostics',privacy:'Privacy',welcome:'Getting started'};
const obProviders=['Google','Anthropic','OpenAI','Local models','Other providers'];
const obDefault=[0,4,2,7,8];
const obAddress=['j•••@example.com','d•••@example.com','w•••@example.com','Desktop','Atlas'];
const obPrompts=s=>s.restricted?['Explain restricted mode.','Help me review a file I select.','Show me how to configure permissions.']:s.onboard?.empty?['Help me start a new project.','Create a command-line app.','Plan before writing code.']:samples;
function obRegister(){
 argumentProviders.login={label:'Connect account',verb:'Review',suggest:(s,q)=>obProviders.map((name,i)=>({name,value:i,note:i===3?'On-device inference':i===4?'Compatible endpoint':'Review sign-in methods'})),run:(s,a)=>obOpen(s,'methods',a.value)};
}
function obState(s){
 return s.onboard??={accounts:s.provider?[{provider:0,id:0,label:'Personal',billing:'Subscription',source:'System store',address:obAddress[0]}]:[],active:0,trust:'Repository',filter:'',tips:true}
}
function obSave(s){
 const a=obState(s),account=a.accounts[a.active];
 if(!s.store||a.scenario)return;
 const save={tips:a.tips,seen:a.seen||[],trusted:a.trust==='Repository'&&!s.restricted,account:account&&account.source!=='Session only'?account:null};
 try{s.store.setItem('zrig-setup-v24-'+s.identity,JSON.stringify(save))}catch{s.notice='Setup is temporary · Storage unavailable'}
}
function obLoad(s){
 try{const x=JSON.parse(s.store?.getItem('zrig-setup-v24-'+s.identity)||'null');if(!x)return;
 const a=obState(s);a.seen=x.seen||[];a.tips=x.tips!==false;
 if(x.account&&options[x.account.id]&&obProviders[x.account.provider]){
  a.accounts=[x.account];a.chatOnly=x.account.id===6;s.provider=registered(s,x.account.id);current(s).override=x.account.id;s.global=x.account.id;
  if(x.account.billing==='API billing')a.needsBudget=true
 }else{a.accounts=[];s.provider=null;s.focus=0}
 if(x.account?.id===7||x.account?.id===6||x.account?.id===9)quickPref(s,'routing.profile','Offline');if(x.account?.id===8)quickPref(s,'routing.profile','Private');
 if(!x.trusted){a.trust='Not trusted';s.gate='ask'}
 }catch{}
}
function obPanel(s,page,extra={}){s.overlay='setup';s.mode='chat';s.ob={page,i:0,...extra}}
function obOpen(s,page,id){
 const a=obState(s);
 if(page==='logout'&&a.accounts.length)obPanel(s,'disconnect',{index:a.active});
 else if(page==='methods'&&id>=3)obPanel(s,id===3?'local':'server',{id});
 else obPanel(s,page==='logout'?'accounts':page,{id})
}
function obConnected(s,id,source='System store',model=obDefault[id],label='Personal',billing=id===3?'Device':id===4?'Private':'Subscription'){
 const a=obState(s),v=current(s),account={provider:id,id:model,source,label,billing,address:obAddress[id]};
 if(a.shared)a.expired=false;
 if(billing!=='API billing'){a.needsBudget=false;a.sessionCap=0;rtState(v).paid=false}
 const match=a.accounts.findIndex(x=>x.provider===id&&x.label===label);
 if(match<0)a.accounts.push(account);else a.accounts[match]=account;
 a.active=match<0?a.accounts.length-1:match;if(label==='Development'&&billing==='Subscription')account.address='team@example.invalid';a.expired=false;a.pending=null;a.filter='';a.chatOnly=model===6;
 s.provider=registered(s,model);s.provider.account=label;s.provider.plan=billing;
 v.override=model;s.global=model;s.setup=-1;s.focus=-1;s.mode='chat';s.overlay='';s.confirm=false;
 if(id!==3&&id!==4&&a.localProfile){quickPref(s,'routing.profile',a.localProfile);delete a.localProfile}
 if((id===3||id===4)&&!a.localProfile)a.localProfile=rtProfile(v);
 if(id===3)quickPref(s,'routing.profile','Offline');
 if(id===4){rtState(v).allowed.push(5);quickPref(s,'routing.profile','Private')}
 s.notice='✓ Connected · '+account.address+' · '+billing;obSave(s)
}
function obTrust(s,mode){
 const a=obState(s);a.trust=mode;s.restricted=mode==='Restricted';s.gate='open';s.trustHelp=false;s.hint=false;s.overlay='';s.focus=s.provider?-1:0;
 prefsIO(s).trusted=!s.restricted&&!a.scenario;initPrefs(s);initConversation(s,current(s),true);
 if(s.restricted)s.notice='Restricted · Conversation only · /trust to review';
 obSave(s)
}
function obPick(s,i){
 const a=obState(s);
 if(i===0&&s.detected&&a.scenario!=='ssh'){obConnected(s,0);return}
 if(i===2&&s.detected){obPanel(s,'billing',{id:2,source:'Environment',scope:0});return}
 obOpen(s,'methods',i)
}
function obChoices(s){
 const a=obState(s),ids=a.offline?[3,4]:s.detected?[0,2,1,3,4]:[1,0,2,3,4];
 return ids.filter(i=>obProviders[i].toLowerCase().includes(a.filter.toLowerCase()))
}
function obPickDraw(s,top,{put,band,right}){
 const a=obState(s),ids=obChoices(s);
 put(2,top,'Choose a provider',fg,1);right(top,a.filter?'Filter · '+a.filter:a.offline?'Offline':s.detected?'2 detected':'Welcome to zrig',sky);
 ids.forEach((id,i)=>{
  const y=top+1+i,on=i===s.focus,key='provider:'+i,known=s.detected&&(id===0||id===2);
  band(y,2,72,on?sea:base,key);put(3,y,on?'❯':' ',sky,1);put(6,y,known?'◆':'+',known?mint:dim);
  put(9,y,obProviders[id],on?sky:fg,on);
  put(28,y,known?id===0?obAddress[0]:'Environment':id===3?'On this machine':id===4?'Private server':'Connect account',dim);
  right(y,known?id===0?'Subscription':'API billing':id===3?'Device':id===4?'Configure':'Sign in',id===2?amber:known?mint:purple,0,null,key,71)
 });
 if(!ids.length)put(4,top+2,'No match · Esc clears the filter',amber);
 put(3,top+6,'Type to filter    Enter Choose    Esc Draft    / Commands',dim)
}
function obTick(s){
 const a=s.onboard;if(!a?.pending)return;
 const t=a.pending;if(t.paused||s.overlay!=='setup'||s.ob.page!=='waiting')return;
 if(--t.ticks<=0){a.pending=null;if(t.fail)obPanel(s,'failure',{id:t.id,error:t.fail});else if(t.fast)obPanel(s,'identity',{id:t.id,source:t.source});else obConnected(s,t.id,a.noStore?'Session only':'System store')}
}
function obWait(s,id,device=false){
 const a=obState(s);a.pending={id,device,source:device?'Device authorisation':'Browser authorisation',ticks:device?96:40,fail:a.failure};delete a.failure;
 obPanel(s,'waiting',{id,device})
}
function obAccount(s,idx){
 const a=obState(s),x=a.accounts[idx];
 if(!x)return;
 if(x.billing==='API billing'){obPanel(s,'billing',{id:x.provider,source:x.source,scope:0});return}
 obConnected(s,x.provider,x.source,x.id,x.label,x.billing)
}
function obView(s){
 const a=obState(s),p=s.ob,v=current(s),id=p.id,who=obProviders[id]||'zrig',acct=a.accounts[p.index??a.active],t=a.pending;
 let title=obCommands[p.page]||'Setup',sub='Workshop',rows=[],body=[],foot='Enter Choose   Esc Back',note='';
 switch(p.page){
 case 'login':rows=obProviders.map((x,i)=>[x,['Account or API','Account or API','API billing','No cloud account','Private endpoint'][i]]);break;
 case 'methods':
  title='Connect '+who;sub='Simulated access';
  rows=id===2?[['Sample API key','Metered'],['Environment reference','Metered']]:[['Browser sign-in','Subscription'],['Device authorisation','Subscription'],['Sample API key','Metered'],['Environment reference','Metered']];
  if(a.remote&&id!==2)rows.unshift(rows.splice(1,1)[0]);
  note='Review the account and billing before sending any request.';break;
 case 'browser':title='Sign in with '+who;body=['Use your '+who+' account to authorise zrig.','Access     Model requests and account availability','Billing    Subscription · eligibility simulated','','No browser will open. No credentials are required.'];foot='Enter Simulate sign-in   Esc Back';break;
 case 'waiting':
  title='Connect '+who;sub='Waiting · '+Math.ceil((t?.ticks||0)/8)+'s';
  body=p.device?['Complete sign-in on another device.','','Verification     example.invalid/device','Sample code      RIG-TEST','','Only sample data is shown.']:['Complete sign-in in your browser.','','Browser          Simulated authorisation','Account          '+obAddress[id],'Fallback         example.invalid/authorise','','You can cancel without losing your draft.'];
  foot=p.device?'Q QR code   Enter Complete   X Expire   Esc Cancel':'Enter Complete   R Retry   D Deny   X Expire   Esc Cancel';break;
 case 'identity':
  title='Confirm account';sub=who;body=['Signed in as     '+(p.work?'team@example.invalid':obAddress[id]),'Account          '+(p.work?'Development':'Personal'),'Access           Subscription · simulated','Default model    '+rtModels[obDefault[id]],'Storage          '+(p.storage||(a.noStore?'Session only':'System store · simulated')),'','You can change models later with F7.'];foot='Enter Use account   A Other account   S Storage   Esc Back';break;
 case 'secret':
  title='API credentials';sub=who;body=['Sample credential only · Do not paste a real key.','','API key      '+(p.sample?'•••• •••• •••• 4821':'[ Use generated sample ]'),'Storage      '+(p.storage||(a.noStore?'Session only':'System store · simulated')),'','Typing and clipboard input are disabled here.','No key is retained in drafts, history or exports.'];foot=p.sample?'Enter Review billing   S Storage   Esc Cancel':'Enter Generate sample   Esc Cancel';break;
 case 'storage':
  title='Credential storage';rows=[['Session only','Forget on exit'],['External reference','Managed source']];if(!a.noStore)rows.push(['System store','Native · simulated']);note=a.noStore?'Secure storage unavailable · No plaintext fallback.':'This workshop only records a source label.';break;
 case 'billing':
  title='Review API billing';sub=who;rows=['$1','$5','$20','Custom'].map((x,i)=>[x,i===3?p.amount?'$'+p.amount:'Enter whole dollars':i===p.i?'Proposed limit':'']);note='Metered API · Separate from subscriptions · '+(p.scope?'Session':'Task');foot='← → Scope   Enter Review   Esc Cancel';break;
 case 'cap':
  title='Confirm metered access';sub=who;body=['Source       '+p.source,'Spending cap $'+p.amount+' · '+(p.scope?'Session':'Current task'),'Billing      API usage, separate from a subscription','','Workshop charges are simulated. No test request is sent.','A local estimate cannot guarantee a provider billing limit.'];foot='Y Accept and connect   Esc Back';break;
 case 'amount':title='Custom spending cap';body=['Whole dollars · 1 to 9999','','USD   '+p.text+'▏'];foot='Enter Review   Esc Back';break;
 case 'local':
  title='Local models';sub='Desktop · 36 GB';rows=[['Qwen 8B · MLX','Installed · 32k'],['Apple AFM','Chat only · 8k'],['Coder 7B',rtHost(s).installed[3]?'Installed · 16k':'4 GB download · 6 GB RAM'],['Atlas · private server',a.offline?'Unavailable':'64k · remote']];
  note='Qwen 8B recommended · No external model connection.';break;
 case 'localConfirm':
  title=rtModels[p.model];sub='On device';body=['Effective window    '+rtCaps[p.model]+'k tokens','Runtime             '+rtHardware[p.model-6][5],'Memory              '+rtHardware[p.model-6][2],'Profile             Offline','',''+(p.model===6?'Short text only · Repository tools stay disabled.':'No account needed. Settings remain editable in F7.')];foot='Enter Use model   Esc Back';break;
 case 'server':
  title='Connect private endpoint';sub='Sample configuration';rows=[['Name','Atlas'],['Protocol','OpenAI compatible'],['Endpoint','https://atlas.example.invalid'],['Authentication','Managed reference'],['Model','Qwen 32B · 64k'],['Destination','Private · another machine']];
  note=p.tested?'Simulated connection ready · No data sent.':'Connection test uses sample metadata only.';foot='T Test   Enter Review   Esc Back';break;
 case 'serverReview':title='Approve private destination?';body=['Atlas · sample managed connection','Prompt, selected code and tool output may be included.','Repository and routing restrictions still apply.','','This workshop sends no data.'];foot='Y Connect   Esc Cancel';break;
 case 'accounts':
  title='F7  Accounts';rows=a.accounts.map((x,i)=>[(i===a.active?'✓ ':'  ')+obProviders[x.provider]+' · '+x.label,i===a.active&&a.expired?'Reconnect':x.billing]);
  rows.push(['+ Connect account','Choose a provider']);note=a.managed?'Organisation managed · Address and billing locked':'Account access and billing are managed separately.';foot='Enter Details   A Add   Esc Back';break;
 case 'account':
  title=obProviders[acct.provider]+' · '+acct.label;body=['Identity     '+(p.reveal?'alex@example.invalid':acct.address),'Access       '+acct.billing,'Source       '+acct.source,'Model        '+rtModels[acct.id],'Status       '+(a.expired?'Reconnect required':'Ready'),'Scope        '+s.identity+' · this checkout'];foot='Enter Switch   I Identity   R Reconnect   D Disconnect';break;
 case 'switch':title='Switch account?';body=[obProviders[acct.provider]+' · '+acct.label+' · '+acct.billing,'Your next request may include earlier conversation and code.','Model and destination restrictions still apply.'];foot='Y Switch   Esc Cancel';break;
 case 'disconnect':title='Disconnect account?';body=[obProviders[acct.provider]+' · '+acct.address,'Affected     '+(a.shared?'6 sample agents':'This workshop identity'),'Pending requests may need a different account.','','Disconnect removes the local reference.','Provider-side revocation is separate.'];foot='Y Disconnect   Esc Cancel';break;
 case 'failure':title='Connection needs attention';sub=who;body=[p.error||'Authorisation expired.',a.shared?'6 agents waiting · one reconnect request':'Your session and draft are retained.','',p.details?'Fixture · AUTH_EXPIRED · no credential values':'Reconnect, choose another account or continue locally.'];foot='Enter Retry   A Accounts   L Local   D Details   Esc Back';break;
 case 'trust':title='Repository trust';sub=a.trust;body=[v.root+' · '+v.ref,'Project files    AGENTS.md · .zrig/config.toml','Trust enables eligible project rules and tools.','Provider disclosure and plug-in approvals stay separate.','','Restricted mode keeps project automation disabled.'];foot='Y Trust   T Session   R Restrict   Esc Back';break;
 case 'privacy':rows=[['Analytics','Off'],['Crash upload','Off'],['Background checks',a.quiet?'Off':'Optional · simulated'],['Input history',repository(s).saving?'Local':'Off'],['Draft recovery',prefValue(v,'sessions.drafts')?'Local':'Off'],['Connected services',a.accounts.length+' accounts'],['Contextual hints',a.tips?'Once':'Off']];note='This prototype makes no external provider requests.';foot='Enter Inspect / toggle   H Reset hints   Esc Back';break;
 case 'doctor':title='zrig doctor';sub='Local checks';rows=[['Account',a.expired?'Reconnect':s.provider?'Ready':'Setup needed'],['zcage',a.broken?'Unavailable':s.restricted?'Restricted':'Protected · fixture'],['zexplore',s.restricted?'Disabled':'Available'],['Storage',a.noStore?'Session only':'System store · fixture'],['Repository',a.trust],['Terminal',[apStyle(s).light?'Mist':'Dark',apStyle(s).mode,apGet(s,'glyphs')].join(' / ')],['Local inference','Optional · MLX available']];rows.sort((x,y)=>Number(/needed|Reconnect|Unavailable/.test(y[1]))-Number(/needed|Reconnect|Unavailable/.test(x[1])));foot='Enter Inspect   T Test connection   X Report   Esc Back';break;
 case 'check':title=p.check[0];body=[p.check[1],'Source · '+(p.check[0]==='Terminal'?'Presentation preferences':'Workshop configuration'),'No network requests or changes made.'];foot='Enter Review options   Esc Back';break;
 case 'report':title='Redacted diagnostic preview';body=['zrig · workshop v24','Account        '+(s.provider?'Configured':'Missing'),'Repository     '+a.trust,'Credential IO  '+(a.noStore?'Session only':'Simulated'),'Protection     '+(a.broken?'Unavailable':'Configured'),'','No paths, identity, prompts or credentials included.'];foot='X Export JSON locally   Esc Back';break;
 case 'commands':title='Setup commands';rows=Object.entries(obCommands).filter(([k,n])=>(k+' '+n).toLowerCase().includes(p.q.toLowerCase())).sort((a,b)=>a[1].localeCompare(b[1])).map(([k,n])=>['/'+k,n]);sub='/'+p.q;foot='Type to filter   Enter Open   Esc Back';break;
 case 'welcome':title='Getting started';body=['Type a prompt, then press Enter.','@ references files. / opens commands.','Enter queues while working. Ctrl+Enter steers.','','F3 History     F4 Subagents     F5 Output','F6 Usage       F7 Models        F8 Commands','Use /trust to review repository access.'];foot='L Login   D Doctor   P Privacy   Esc Back';break;
 }
 return {title,sub,rows,body,foot,note}
}
function obDraw(s,{frame,line,put,end,clip}){
 const p=s.ob,{title,sub,rows,body,foot,note}=obView(s);
 if(p.qr){
  frame('Device sign-in','Sample only',sky);
  obQR.forEach((text,i)=>put(5,3+i,text,base,0,fg));
  put(42,8,'Sample verification',sky,1);put(42,10,'example.invalid/device',fg);
  put(42,12,'RIG-TEST',mint,1);put(42,14,'Esc Back',dim);return
 }
 frame(title,sub,['cap','failure','disconnect','trust','billing'].includes(p.page)?amber:sky);
 const offset=Math.max(0,p.i-6);rows.slice(offset,offset+7).forEach(([name,val],j)=>{const i=j+offset,y=j+7,id='ob:'+i;line(y,i===p.i,id);put(7,y,clip(name,31),i===p.i?sky:fg,1,null,id);end(y,clip(val,32),i===p.i?mint:dim,id)});
 body.forEach((x,i)=>put(5,7+i,clip(x,65),i?fg:sky,!i));put(5,14,clip(note,65),dim);put(5,15,clip(p.msg||'',65),amber);put(5,16,clip(foot,66),mint,1)
}
function obKey(s,key){
 const a=obState(s),p=s.ob,v=current(s),k=key.toLowerCase(),ok=key==='Enter',i=p.i,id=p.id,acct=a.accounts[p.index??a.active],view=obView(s);
 const push=(page,x={})=>obPanel(s,page,{back:p,...x}),back=()=>{if(p.back)s.ob=p.back;else s.overlay=''};
 if(k==='escape'){if(p.qr){p.qr=false;a.pending.paused=false;return}a.pending=null;back();return}
 if(key.startsWith('paste:')||key.startsWith('write:'))return;
 if(key.startsWith('ob:')){p.i=+key.slice(3);return}
 if(k==='arrowup'||k==='arrowdown'){p.i=(i+(k==='arrowdown'?1:-1)+view.rows.length)%(view.rows.length||1);return}
 p.msg='';
 switch(p.page){
 case 'commands':
  if(ok&&p.q.startsWith('login ')){const n=obProviders.findIndex(x=>x.toLowerCase().startsWith(p.q.slice(6)));if(n>=0)obOpen(s,'methods',n);else p.msg='Unknown provider';return}
  if(ok&&view.rows[i])obOpen(s,view.rows[i][0].slice(1));else if(k==='backspace'||/^[a-z ]$/.test(k)){p.q=k==='backspace'?p.q.slice(0,-1):(p.q+k).slice(0,16);p.i=0}break;
 case 'login':if(ok)obOpen(s,'methods',i);break;
 case 'methods':
  if(ok){const method=view.rows[i][0];if(method.startsWith('Browser'))push('browser',{id});else if(method.startsWith('Device'))obWait(s,id,true);else if(method.startsWith('Sample'))push('secret',{id});else push('billing',{id,scope:0,source:'Environment'})}break;
 case 'browser':if(ok)obWait(s,id);break;
 case 'waiting':
  if(k==='q'&&p.device&&a.pending){p.qr=!p.qr;a.pending.paused=p.qr;return}
  if(ok&&a.pending){a.pending.fast=true;a.pending.ticks=1;obTick(s)}
  if(k==='r')obWait(s,id,p.device);
  if(['x','d'].includes(k)){a.pending=null;obPanel(s,'failure',{id,error:k==='x'?'Authorisation expired.':'Access was declined.'})}break;
 case 'identity':
  if(k==='a')p.work=!p.work;if(k==='s')push('storage');
  if(ok)obConnected(s,id,p.storage||(a.noStore?'Session only':'System store'),obDefault[id],p.work?'Development':'Personal');break;
 case 'storage':if(ok){p.back.storage=view.rows[i][0];back()}break;
 case 'secret':
  if(k==='s')push('storage');
  if(ok){if(p.sample)push('billing',{id,source:p.storage||(a.noStore?'Session only':'System store'),scope:0});else p.sample=true}break;
 case 'billing':
  if(['arrowleft','arrowright'].includes(k))p.scope=1-p.scope;
  if(ok){if(i===3)push('amount',{text:'',id});else push('cap',{id,source:p.source,amount:[1,5,20][i],scope:p.scope})}break;
 case 'amount':
  if(/^\d$/.test(k))p.text=(p.text+k).slice(0,4);
  if(k==='backspace')p.text=p.text.slice(0,-1);
  if(ok&&+p.text)push('cap',{id,amount:+p.text,scope:p.back.scope,source:p.back.source});break;
 case 'cap':
  if(k==='y'){const r=rtState(v);r.paid=true;rtBudget(v).limit=p.amount*100;a.needsBudget=false;a.sessionCap=p.scope?p.amount*100:0;
   obConnected(s,id,p.source,obDefault[id],'Development','API billing')}break;
 case 'local':
  if(ok){if(i===3){if(a.offline)p.msg='Private endpoint unavailable while offline';else push('server');break}
   if(i===2&&!rtHost(s).installed[3]){if(a.offline)p.msg='A download requires a connection.';else rtPanel(s,'model',{id:9});break}
   push('localConfirm',{model:[7,6,9][i]})}break;
 case 'localConfirm':if(ok)obConnected(s,3,'On device',p.model,'Desktop');break;
 case 'server':
  if(a.offline){p.msg='Unavailable while offline';break}
  if(k==='t')p.tested=true;if(ok)push('serverReview');break;
 case 'serverReview':if(k==='y')obConnected(s,4,'Managed reference',8,'Atlas');break;
 case 'accounts':
  if(a.managed&&(k==='a'||ok&&i===a.accounts.length)){p.msg='Managed by organisation policy';break}if(k==='a'||ok&&i===a.accounts.length)push('login');else if(ok)push('account',{index:i});break;
 case 'account':
  if(k==='i')p.reveal=!p.reveal;
  if(k==='d')push('disconnect',{index:p.index});
  if(k==='r')obOpen(s,'methods',acct.provider);
  if(ok)push('switch',{index:p.index});break;
 case 'switch':if(k==='y')obAccount(s,p.index);break;
 case 'disconnect':
  if(a.managed){p.msg='Managed by organisation policy';return}
  if(k==='y'){
   a.accounts.splice(p.index,1);if(p.index===a.active){s.provider=null;s.focus=0;a.active=-1;a.expired=true;rtState(v).paid=false;rtState(v).allowed=[]}else if(p.index<a.active)a.active--;
   s.overlay='';s.notice='Disconnected · /login to reconnect';obSave(s)
  }break;
 case 'failure':
  if(k==='d')p.details=!p.details;if(ok)obOpen(s,'methods',id??0);if(k==='a')obOpen(s,'accounts');if(k==='l')obOpen(s,'local');break;
 case 'trust':if(['y','r','t'].includes(k))obTrust(s,k==='y'?'Repository':k==='t'?'Session':'Restricted');break;
 case 'privacy':
  if(k==='h'){a.seen=[];a.tips=true;p.msg='Hints reset'}
  if(ok){if(i<2)p.msg='Disabled in this workshop';if(i===2)a.quiet=!a.quiet;if(i===5)push('accounts');if(i===6)a.tips=!a.tips;if(i===3||i===4){if(s.provider&&!s.restricted)openSettings(s,i===3?'sessions.history':'sessions.drafts');else p.msg='Configure after setup.'}}obSave(s);break;
 case 'doctor':if(k==='x')push('report');if(ok)push('check',{check:view.rows[i]});if(k==='t')p.msg=a.offline?'Offline · Local models available':'Simulated connection test passed · No charge';break;
 case 'check':if(ok){const x=p.check[0];if(x==='zcage'&&a.broken){a.broken=false;p.msg='Simulated protection restored'}else if(x==='Terminal'){s.graphics=false;p.msg='ASCII enabled'}else obOpen(s,x==='Account'?'accounts':x==='Local inference'?'local':x==='Storage'?'privacy':'trust')}break;
 case 'report':if(k==='x')try{prefsIO(s).export('zrig-doctor-'+Date.now()+'.json',JSON.stringify(view.body));p.msg='Redacted report exported'}catch{p.msg='Export unavailable'}break;
 case 'welcome':if(['l','d','p'].includes(k))push(({l:'login',d:'doctor',p:'privacy'})[k]);break
 }
}
function obScenario(s,x){
 const a=obState(s);a.scenario=x;a.remote=x==='ssh';a.noStore=x==='storage';a.offline=x==='offline';a.empty=x==='empty';a.shared=x==='agents';a.broken=x==='broken';
 if(x==='restricted'){obTrust(s,'Restricted');return}
 if(x==='existing')return;
 obTrust(s,'Session');s.notice='';
 if(x==='multiple'){obConnected(s,0);obConnected(s,1,'System store',4,'Development');obOpen(s,'accounts')}
 if(['expired','agents','wrong','limit','broken','managed'].includes(x)){
  obConnected(s,0);a.expired=['expired','agents'].includes(x);if(x==='limit')s.limited=0;
  if(x==='broken')obOpen(s,'doctor');else if(x==='managed'){a.managed=true;obOpen(s,'accounts')}
  else if(x==='wrong')obPanel(s,'identity',{id:0});else obPanel(s,'failure',{id:0,error:x==='limit'?'Allowance exhausted · Review another connection.':'Authorisation expired.'})
 }
 if(x==='browser')obPanel(s,'browser',{id:0});
 if(x==='ssh')obWait(s,0,true);
 if(x==='api'||x==='storage')obPanel(s,'secret',{id:2});
 if(x==='local'||x==='offline')obOpen(s,'local');
 if(x==='spark')obOpen(s,'server');
 if(x==='empty')obConnected(s,0)
}
