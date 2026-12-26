const fs=require('node:fs'),path=require('node:path'),assert=require('node:assert/strict');
const read=f=>fs.readFileSync(path.join(__dirname,f),'utf8');
const src=read('src/core.js')+'\n'+read('src/composer.js')+'\n'+read('src/files.js')+'\n'+read('src/permissions.js')+'\n'+read('src/extensions.js')+'\n'+read('src/knowledge.js')+'\n'+read('src/context.js')+'\n'+read('src/routing.js')+'\n'+read('src/onboarding.js')+'\n'+read('src/ledger.js')+'\n'+read('src/proof.js')+'\n'+read('src/allocation.js')+'\n'+'const lcBench='+fs.readFileSync(path.join(__dirname,'bench/results/summary.json'),'utf8')+';\n'+read('src/lifecycle.js')+'\n'+read('src/execution.js')+'\n'+read('src/control.js')+'\n'+read('src/appearance.js')+'\n'+read('src/contracts.js')+'\n'+read('src/config.js')+'\n'+read('src/settings.js');
for(const f of ['out/zrig.cjs','out/zrig.html'])assert.ok(read(f).includes(src));
const {session,current,commands,choice,repository}=new Function(src+'; return {session,current,commands,choice,repository}')();
for(const min of [false,true]){
 const p=session(),s=p.state,v=()=>current(s);
 s.graphics=false;s.min=min;
 const show=()=>{const g=p.grid();assert.equal(g.length,24);for(const row of g)assert.equal(row.length,76);return g.map(r=>r.map(c=>c[0]).join('')).join('\n')};
 const has=t=>assert.ok(show().includes(t),'Expected '+t+' in\n'+show());
 const send=(...keys)=>keys.forEach(k=>{p.key(k);show()});
 const step=n=>{while(n--)p.advance();show()};
 const order=commands(s).map(x=>x[0]);
 has('Recent sessions');send('firstRun','Enter');has('Press Y');send('F1');has('About repo');send('Escape','Escape');has('Do you trust');send('n');has('Exited');
 send('manualSetup','y','Tab','Enter','Enter');has('Simulate sign-in');send('Enter','Enter','Enter');has('Try a prompt');
 send('Tab','Enter','Enter');step(26);has('CSV export uses');
 send('reset','@','c','s','v','Tab');has('src/report/csv.rs');send('Escape','write:Fix the export','Enter');
 assert.equal(v().job.files.length,1);step(24);has('Tab Review');send('write:Run a second test.','Enter','write:No API change','Ctrl+Enter','write:Unsent draft','Tab','Enter');has('Approval request');step(70);assert.equal(v().job.clock,24);
 send('Space','ArrowLeft','Enter');step(28);has('Run export tests');
 const run=v(),initial=s.active;
 send('F4','Enter','Enter');has('Activity');send('F8');has('All commands');assert.deepEqual(commands(s).map(x=>x[0]),order);
 send('Escape');has('Activity');send('F5','Enter','/','q','u','o','t','e');has('quote');send('F8','Escape');has('quote');
 send('Escape','Escape','Escape','F2','ArrowDown','Enter');assert.notEqual(s.active,initial);step(15);
 send('F2','Home','ArrowUp','Enter');assert.equal(s.active,initial);
 send('finishDemo');has('24 export tests passed');assert.equal(run.draft,'Unsent draft');step(8);assert.equal(v().turns.length,2);
 send('write:Another test','Enter','Escape','Escape');assert.equal(v().status,'Running');send('slashDemo','filter:stop','Enter','End','Enter');assert(v().held);has('Held');send('runHeld');has('Running');send('finishDemo');has('Tab Review');send('Tab','ArrowRight','Enter');has('Edit denied');
 send('example','questionDemo','Tab','3','x','Escape','Tab','Enter');assert.equal(v().job.answer,'x');
 send('finishDemo','phoneDemo');step(17);send('failDemo','finishDemo');has('1 failed');send('F5','Enter');has('Exit 101');send('Escape','Escape','ArrowDown','ArrowUp','Enter');has('Operation');
 send('reset','continueDemo');assert.equal(s.active,1);send('F6');has('29% full');send('h','Enter');has('Summary #3');send('F3');has('Linux runner');send('Escape','Escape','Escape','t');has('Tool results');
 send('reset','example','fallbackDemo','ArrowDown','Enter','Enter','limit');has('Fallback · Claude Sonnet');step(64);assert.equal(choice(s),4);send('Tab','ArrowLeft','Enter','finishDemo','write:Check it','Enter');assert.equal(choice(s),0);has('Back to Gemini Pro');
 send('reset','example','limit');has('Paused');step(64);has('Resumed');send('finishDemo','Tab','ArrowLeft','Enter','finishDemo');
 send('F8','filter:branch','Enter','Enter');assert.ok(v().parent!=null);send('F8','filter:rename','Enter','a','b','Enter');assert.equal(v().title,'ab');
 send('F7','ArrowDown','Enter','Enter');assert.equal(choice(s),1);
 send('reset','continueDemo','pressureDemo');has('Compacted');send('F3','F8','filter:files','Enter');has('Recent & modified');
 send('reset','continueDemo','Home','/','r','e','ArrowDown');
 const before=v().draft;has('Cargo plugin');has('Review last test run');assert.equal(s.more,1);
 has('Slash commands');has('Draft saved');has('/replay');has('/rename');has('Cargo plugin');has('without running');assert.equal(s.more,1);
 send('Escape');assert.equal(v().draft,before);assert.equal(v().cursor,0);
 send('/','r','e','ArrowDown','Enter');has('cargo test');assert.equal(v().draft,before);assert.equal(v().queue.length,0);
 send('Escape','Escape','/','u','s','a','g','e','Enter');has('F6  Usage');send('Escape');assert.equal(v().draft,before);
 send('/','F8');has('All commands');has('1–5 /');assert.deepEqual(commands(s).map(r=>r[0]),order);
 send('Escape','/','z','z','z','Enter');has('No matching commands');send('Escape');assert.equal(v().draft,before);
 send('reset',...'/tmp');has('No matching commands');assert.equal(v().draft,'');
 send('/');assert.equal(v().draft,'/tmp/');assert.equal(s.overlay,'');assert.equal(v().cursor,5);
 send(...'report.csv');assert.equal(v().draft,'/tmp/report.csv');assert.equal(v().queue.length,0);
 send('reset','write:/tmp/');assert.equal(v().draft,'/tmp/');assert.equal(s.overlay,'');
 send('a','/');assert.equal(v().draft,'/tmp/a/');assert.equal(s.overlay,'');
 send('reset',...'/modle','Enter');has('No matching commands');assert.equal(v().draft,'');
 send('Tab');assert.equal(v().draft,'/modle');
 send('reset',...'/model/data');assert.equal(v().draft,'/model/data');assert.equal(s.overlay,'');
 send('reset',...'/rename UI/UX');has('Session title');assert.equal(s.term,'rename UI/UX');
 send('Enter');assert.equal(v().title,'UI/UX');assert.equal(v().draft,'');
 const path='/'+ 'a'.repeat(76)+'/data/report.csv';
 send('reset','write:'+path);assert.equal(v().draft,path);assert.equal(v().cursor,path.length);
 send('reset',...path);assert.equal(v().draft,path);assert.equal(v().cursor,path.length);
 send('reset','continueDemo','Home',...'/tmp/report.csv');assert.equal(v().draft,'/tmp/report.csv'+before);
 assert.equal(v().cursor,15);assert.equal(v().queue.length,0);
 send('reset','write:'+'x'.repeat(158),'slashDemo','filter:tmp/report.csv');
 assert.equal(v().draft,'/tmp/report.csv'+'x'.repeat(158));
 send('reset','F8','filter:tmp/report.csv');has('All commands');assert.equal(v().draft,'');
 send('reset','/');has('1–3 /');assert(!show().includes('All commands'));
 for(const item of commands(s)){
  send('filter:'+({newSession:'new',filesDemo:'files',exitApp:'exit',inspectDemo:'inspect'}[item[1]]||item[1]));
  assert.equal(commands(s)[0][1],item[1]);has(item[0])
 }
 send('filter:','PageDown');assert.equal(s.more,3);send('End');assert.equal(s.more,commands(s).length-1);send('Home','Backspace');assert.equal(s.overlay,'');
 send('write:Keep this draft','slashDemo','filter:usage','Escape');assert.equal(v().draft,'Keep this draft');assert.equal(v().cursor,15);
 send('slashDemo','m','o');has('→ Complete');
 assert.equal(p.grid()[17][17][4],'ArrowRight');
 send('ArrowRight');assert.equal(s.term,'model ');has('Gemini Flash');assert.equal(s.more,0);
 send(...'son');has('→ Complete');send('ArrowRight');assert.equal(s.term,'model Claude Sonnet');
 has('/model Claude Sonnet');assert(!show().includes('→ Complete'));assert.equal(choice(s),0);
 send('ArrowRight');assert.equal(s.term,'model Claude Sonnet');assert.equal(s.overlay,'more');
 send('Escape');assert.equal(v().draft,'Keep this draft');assert.equal(v().cursor,15);
 send('reset','/','m','o','Tab');assert.equal(v().draft,'/mo');
 send('reset','/','filter:ex','ArrowRight');assert.equal(s.term,'exit');assert.equal(s.gate,'open');
 assert(!show().includes('→ Complete'));send('ArrowRight');assert.equal(s.gate,'open');
 send('filter:zzz','ArrowRight');assert.equal(s.term,'zzz');has('No matching commands');
 send('F8','ArrowRight');assert.equal(s.more,1);assert.equal(s.term,'');
 send('reset','continueDemo','Home','/','r','e','ArrowDown','ArrowRight');
 assert.equal(s.term,'replay ');has('previous');send('ArrowDown','Enter');has('Exit 101');
 send('reset','/','m','o','ArrowRight',...'son','Enter');has('F7  Apply model');assert.equal(choice(s),0);
 send('reset','continueDemo','slashDemo','filter:model cla','ArrowDown','ArrowRight');
 assert.equal(s.term,'model Claude Opus');assert.equal(s.more,0);send('Enter');has('F7  Apply model');
 assert.equal(s.target,5);assert.equal(choice(s),0);send('Escape','Escape','slashDemo');
 for(const [partial,complete] of [['permission ask','permission Ask to edit'],['effort med','effort Medium'],['usage lim','usage limits'],['replay failed','replay previous']]){
  send('filter:'+partial,'ArrowRight');assert.equal(s.term,complete);assert.equal(s.overlay,'more');assert(!show().includes('→ Complete'))
 }
 send('Enter');has('Exit 101');
 send('reset','/','filter:rename   Test name  ','ArrowRight');assert.equal(s.term,'rename   Test name  ');
 send('filter:model zzz','ArrowRight');assert.equal(s.term,'model zzz');has('No matching models');
 send('filter:model son','ArrowRight','Tab');assert.equal(v().draft,'/model Claude Sonnet');assert.equal(choice(s),0);
 send('reset','continueDemo','Home','/',...'model ');has('Gemini Flash');has('1–3 / 10');
 const draft=v().draft,queued=v().queue.length;
 send('Backspace');has('Slash commands');has('Space shows models');send('Enter');assert.equal(s.page,'list');
 send('Escape','slashDemo','filter:model zzz','Enter');has('No matching models');assert.equal(choice(s),0);
 send('filter:model sonnet','Enter');has('F7  Apply model');assert.equal(s.target,4);assert.equal(choice(s),0);
 send('Escape','Escape');assert.equal(choice(s),0);assert.equal(v().draft,draft);
 send('slashDemo',...'model ', 'End',...Array(5).fill('ArrowUp'),'Enter','Enter');assert.equal(choice(s),4);assert.equal(v().draft,draft);
 send('slashDemo','filter:rename ','Enter');has('Type a new session title');
 send('filter:rename '+'x'.repeat(41),'Enter');has('up to 40 characters');
 send('filter:rename Fix authentication','Enter');assert.equal(v().title,'Fix authentication');assert.equal(v().draft,draft);
 send('slashDemo','filter:replay ');has('Cargo plugin');has('previous');send(...'failed','Enter');has('Exit 101');assert.equal(s.agent,3);
 assert.equal(v().draft,draft);assert.equal(v().queue.length,queued);
 send('Escape','Escape','slashDemo','filter:usage limits','Enter');assert.equal(s.tab,2);has('Connected accounts');
 send('Escape','slashDemo','filter:effort high','Enter');has('Reasoning effort');send('Enter');assert.equal(s.saved[4],'High');
 send('slashDemo','filter:permission plan','Enter');assert.equal(s.permIndex,1);send('Escape');assert(!v().permission);
 send('slashDemo','filter:model son','F8');has('All commands');assert.deepEqual(commands(s).map(r=>r[0]),order);
 send('reset','write:/model sonnet','Enter');assert.equal(s.target,4);assert.equal(s.page,'scope');
 send('reset','/','filter:replay ','Enter');has('No matching test runs');
 send('filter:model sonnet','Tab');assert.equal(v().draft,'/model sonnet');
 send('reset','continueDemo','slashDemo');s.limited=2;send('filter:model son','ArrowRight','Enter');has('Limit reached');assert.equal(s.overlay,'more');assert.equal(s.term,'model son');
 s.limited=-1;v().pct=142;send('filter:model flash','Enter','Enter');has('Context too large');assert.equal(choice(s),0);
 // The captured prefix stays fixed across previews, including queued and steered text.
 send('configured','y','write:Check CSV exports','Enter','/','filter:usage limits','Enter','Escape',
      'write:Check JSON exports','Enter','write:Please check the printer','Ctrl+Enter',
      'write:check','ArrowUp');
 const composer=()=>show().split('\n')[20];
 has('Matches');has('2 / 2');assert(composer().includes('Check JSON exports'));
 send('ArrowUp','ArrowUp');has('1 / 2');assert(composer().includes('Check CSV exports'));
 send('ArrowDown');assert(composer().includes('Check JSON exports'));
 send('ArrowDown');assert.equal(s.recall,null);assert.equal(v().draft,'check');assert.equal(v().cursor,5);
 send('write:Check more','ArrowLeft','ArrowLeft','ArrowLeft','ArrowLeft','ArrowLeft','ArrowUp');
 has('2 / 2');send('Escape');assert.equal(v().draft,'Check more');assert.equal(v().cursor,5);
 send('End','ArrowUp','ArrowUp');has('No matching inputs');assert.equal(v().draft,'Check more');
 send('Escape');assert.equal(v().status,'Running');assert.equal(s.recall,null);
 send('write:Check J','ArrowUp');has('1 / 1');send('ArrowRight','!');
 assert.equal(v().draft,'Check JSON exports!');assert.equal(repository(s).inputs[2].text,'Check JSON exports');
 send('write:Please','ArrowUp','Enter');assert.equal(v().queue.at(-1),'Please check the printer');assert.equal(v().draft,'Please');
 send('write:','ArrowUp');has('Input history');has('4 / 4');send('Escape');
 send('/','u','s','Tab','ArrowUp');has('Command');has('1 / 1');assert(composer().includes('/usage limits'));
 send('Enter');has('Connected accounts');assert.equal(v().draft,'/us');
 send('reset','write:Unmatched','ArrowUp');has('No matching inputs');send('!');assert.equal(v().draft,'Unmatched!');
 // Browse in submission order without touching the live draft or running work.
 send('configured','y','write:Check report exports','Enter','/',...'usage lim','Enter','Escape',
      'write:Test the parser','Enter','write:Focus on CSV','Ctrl+Enter','write:Saved draft','Home');
 const originalQueue=v().queue.slice();
 const historyTexts=()=>repository(s).inputs.map(e=>e.text);
 assert.deepEqual(historyTexts(),['Check report exports','/usage limits','Test the parser','Focus on CSV']);
 for(const text of historyTexts().reverse()){
  send('ArrowUp');has('Input history');assert(show().split('\n')[20].includes(text));
  assert.equal(v().draft,'Saved draft');assert.equal(v().cursor,0);
 }
 send('ArrowUp');has('1 / 4');send('ArrowDown');has('Run Enter');has('/usage limits');
 send('ArrowDown','ArrowDown','ArrowDown');assert.equal(s.recall,null);has('Saved draft');assert.equal(v().cursor,0);
 assert.deepEqual(v().queue,originalQueue);assert.equal(v().turns.length,1);
 send('ArrowUp','Escape');assert.equal(v().status,'Running');assert.equal(v().draft,'Saved draft');
 send('ArrowUp','ArrowUp','ArrowUp','Enter');has('Connected accounts');assert.deepEqual(v().queue,originalQueue);
 send('Escape','ArrowUp','ArrowRight');assert.equal(s.term,'usage limits');send('Escape');assert.equal(v().cursor,0);
 send('ArrowUp','ArrowUp','ArrowRight','!');assert.equal(v().draft,'Focus on CSV!');
 assert.equal(historyTexts()[3],'Focus on CSV');
 send('Home','ArrowUp','ArrowUp','Enter');assert.equal(v().queue.at(-1),'Focus on CSV');assert.equal(v().draft,'Focus on CSV!');
 send('reset','/','filter:model son','Enter','Escape','Escape','ArrowUp');has('/model Claude Sonnet');assert.equal(choice(s),0);
 send('Enter');has('F7  Apply model');assert.equal(s.target,4);assert.equal(choice(s),0);
 send('configured','y','/','filter:rename Daily','Enter','ArrowUp','ArrowRight','!','Enter');assert.equal(v().title,'Daily!');
 assert.deepEqual(historyTexts(),['/rename Daily','/rename Daily!']);
 send('reset',...'/model','Tab','Enter','ArrowUp');has('Prompt');send('Enter');
 assert.equal(v().queue[0],'/model');assert.equal(s.overlay,'');
 send('configured','y','write:Check A','Enter','/','filter:zzz','Enter','Escape','F8','filter:usage','Enter','Escape');
 assert.deepEqual(historyTexts(),['Check A']);
 send('write:Queued once','Enter','finishDemo');step(9);assert.deepEqual(historyTexts(),['Check A','Queued once']);
 send('slashDemo','filter:rename Source','Enter','newSession','ArrowUp');has('/rename Source');
 send('Escape','previous','Home','ArrowUp');has('/rename Source');
 const beforeBranch=historyTexts();
 send('Escape','F8','filter:branch','Enter','Enter','ArrowUp');has('/rename Source');
 assert.deepEqual(historyTexts(),beforeBranch);
 send('reset','continueDemo','slashDemo','filter:replay failed','Enter','Escape','Escape','Home','ArrowUp');
 has('/replay previous');send('Enter');has('Exit 101');
 // A repeated command still executes each time. Collapse only adjacent history entries.
 send('configured','y');
 for(let n=0;n<5;n++){
  send('/','filter:usage','Enter');has('F6  Usage');send('Escape')
 }
 assert.deepEqual(historyTexts(),['/usage']);
 send('ArrowUp','Enter');has('F6  Usage');send('Escape','ArrowUp');has('1 / 1');
 send('Escape','write:Check CSV','Enter','write:Check CSV','Enter','write:Check CSV','Enter');
 assert.deepEqual(v().queue,['Check CSV','Check CSV']);assert.deepEqual(historyTexts(),['/usage','Check CSV']);
 send('/','filter:usage','Enter','Escape','/','u','s','Tab','ArrowUp');
 has('2 / 2');send('ArrowUp');has('1 / 2');send('Escape');
 assert.deepEqual(historyTexts(),['/usage','Check CSV','/usage']);
 send('write:/usage','Enter');assert.equal(v().queue.at(-1),'/usage');
 send('ArrowUp');has('Prompt');send('ArrowUp');has('Command');
 assert.deepEqual(historyTexts(),['/usage','Check CSV','/usage','/usage']);
 send('configured','y','write:Check','Enter','write:check','Enter','write:Check','Enter');
 assert.deepEqual(historyTexts(),['Check','check','Check']);
 // The same checkout shares input recall, including across different Git refs.
 send('reset','write:Check the release archive','Enter','finishDemo','write:Original draft');
 const source=v(),sourceTurns=JSON.stringify(source.turns);
 send('slashDemo','filter:usage limits','Enter','Escape','slashDemo','filter:new','Enter');
 assert.notEqual(v().id,source.id);assert.equal(v().root,source.root);
 assert.equal(v().draft,'');assert.equal(v().turns.length,0);assert.equal(v().pct,0);
 send('ArrowUp');has('/new');send('ArrowUp');has('/usage limits');has('Command · zrig');
 send('ArrowUp');assert(composer().includes('Check the release archive'));
 send('Escape','write:Check the release','ArrowUp');has('1 / 1');has('Prompt · zrig');
 assert.equal(v().turns.length,0);assert.equal(v().pct,0);assert.equal(source.draft,'Original draft');
 send('Enter');assert.deepEqual(v().turns.map(t=>t[0]),['Check the release archive']);
 assert.equal(JSON.stringify(source.turns),sourceTurns);assert.equal(source.draft,'Original draft');
 send('F2','query:Windows installer','Enter');assert.notEqual(v().ref,source.ref);
 send('write:Check the release','ArrowUp');assert(composer().includes('Check the release archive'));
 send('Escape','write:Check the release archive','Enter'); // adjacent across sessions
 assert.equal(historyTexts().filter(t=>t==='Check the release archive').length,2);
 send('F2','query:glyphs','Enter');has('~/dev/zterm');
 assert.equal(historyTexts().length,2);assert(!historyTexts().includes('/usage limits'));
 send('write:Check the release','ArrowUp');has('No matching inputs');
 send('Escape','write:Render a ligature','Enter','finishDemo','newSession','ArrowUp');
 has('Prompt · zterm');assert(composer().includes('Render a ligature'));
 assert.equal(v().turns.length,0);send('Escape','F2','query:Linux release','Enter','Home','ArrowUp');
 has('Prompt · zrig');assert(!historyTexts().includes('Render a ligature'));
 assert(composer().includes('Check the release archive'));
 send('Escape','F7','ArrowDown','Enter','ArrowDown','Enter');assert.equal(choice(s),1);
 send('F2','query:glyphs','Enter');assert.equal(choice(s),0);
 send('F2','query:Linux release','Enter');assert.equal(choice(s),1);
 send('configured','y');assert.equal(historyTexts().length,0);
 // One identity can reuse submissions within its checkout. Another identity
 // on the exact same path and branch gets a separate history and draft.
 send('reset','write:Verify release artifacts','Enter','finishDemo','/','filter:usage limits','Enter','Escape',
      'write:Unsent lead draft','Home','ArrowUp');
 has('/usage limits');const leadRoot=v().root,leadRef=v().ref;
 send('switchAgent');const reviewer=p.state;
 assert.equal(reviewer.identity,'rig-review');assert.equal(reviewer.min,min);
 assert.equal(current(reviewer).root,leadRoot);assert.equal(current(reviewer).ref,leadRef);
 const reviewHistory=()=>repository(reviewer).inputs.map(e=>e.text);
 assert.deepEqual(reviewHistory(),['Review the CSV quoting tests.']);
 send('write:Verify release','ArrowUp');has('No matching inputs');assert(!show().includes('Unsent lead draft'));
 send('Escape','write:','F2','query:Verify release');has('No sessions found');
 send('Escape','Escape','/','filter:rename Review only','Enter','write:Review build steps','Enter','finishDemo');
 send('newSession','write:Review build','ArrowUp');has('Review build steps');
 assert.equal(current(reviewer).turns.length,0);assert(!reviewHistory().includes('/usage limits'));
 send('Escape','prefix','a');assert.equal(p.state,s);assert.equal(s.identity,'rig-lead');
 assert.equal(v().draft,'Unsent lead draft');assert.equal(v().cursor,0);assert.equal(s.recall,null);
 assert(!historyTexts().includes('Review build steps'));assert(!historyTexts().includes('/rename Review only'));
 send('newSession','write:Verify release','ArrowUp');has('Verify release artifacts');
 send('Escape','write:Review build','ArrowUp');has('No matching inputs');
 send('switchAgent');assert.equal(p.state,reviewer);assert.equal(current(reviewer).draft,'Review build');
 send('Home','ArrowUp','ArrowUp');has('/rename Review only');
 send('switchAgent','reset','switchAgent');assert(!repository(p.state).inputs.some(i=>i.text==='Review build steps'));
 send('switchAgent');
 send('reset');
 send('Escape','F8','filter:exit','Enter');has('Session ended');
 console.log((min?'Minimal':'Pulse')+' integration passed')
}

// Adapter contract. A new player only restores eligible submissions.
for(const min of [false,true]){
 const disk=new Map(),store={getItem:k=>disk.get(k),setItem:(k,v)=>disk.set(k,v)};
 let p;
 const launch=()=>{p=session(store);p.state.min=min};
 const send=(...keys)=>keys.forEach(k=>p.key(k));
 const inputs=()=>repository(p.state).inputs.map(i=>i.text);
 const panel=()=>p.grid().map(row=>row.map(c=>c[0]).join('')).join('\n');
 launch();assert.equal(disk.size,0);
 send('write:Verify build 71','Enter','write:Queued item','Enter','write:Change plan','Ctrl+Enter',
      'slashDemo','filter:usage limits','Enter','Escape','write:Unsent example');
 const data=()=>JSON.parse([...disk.values()][0]);
 assert.deepEqual(data().entries.map(e=>e.id),[1,2,3,4]);
 assert.deepEqual(data().entries.map(({text,command})=>({text,command})),[{text:'Verify build 71',command:false},{text:'Queued item',command:false},
  {text:'Change plan',command:false},{text:'/usage limits',command:true}]);
 launch();assert.equal(current(p.state).draft,'');assert.equal(current(p.state).turns.length,0);
 send('ArrowUp');assert(panel().includes('/usage limits'));send('Escape','F8','filter:save input','Enter');
 assert(panel().includes('Save input history'));send('ArrowDown','Enter');assert.equal(data().enabled,false);
 send('write:Private one','Enter','ArrowUp');assert(panel().includes('Private one'));
 send('Escape','switchAgent');assert(repository(p.state).saving);assert(!inputs().includes('Verify build 71'));
 send('write:Review 17','Enter','switchAgent','F2','query:glyphs','Enter');
 assert(repository(p.state).saving);assert(!inputs().includes('Private one'));
 send('write:Test glyph 71','Enter');
 launch();assert(!repository(p.state).saving);assert(!inputs().includes('Private one'));assert(!inputs().includes('Verify build 71'));
 send(...'/recall ');assert.equal(p.state.more,1);send('Escape','write:Private two','Enter',
  'slashDemo','filter:recall on','Enter','write:Visible again','Enter');
 assert(!JSON.stringify([...disk]).includes('Private'));
 launch();assert.deepEqual(inputs().slice(-2),['/usage limits','Visible again']);assert(!inputs().includes('Test glyph 71'));
 send('F2','query:glyphs','Enter');assert.equal(inputs().at(-1),'Test glyph 71');
 send('switchAgent');assert.equal(inputs().at(-1),'Review 17');
 for(const getItem of [()=>'{',()=>{throw Error('denied')},()=>null]){
  p=session({getItem,setItem(){throw Error('full')}});
  send('write:Still works','Enter','ArrowUp');assert(panel().includes('Still works'));
  send('Escape','slashDemo','filter:recall ');assert(panel().includes('Storage unavailable'));assert(!repository(p.state).saving)
 }
 console.log('Persistence and fallback passed',min?'Minimal':'Pulse')
}

// Search every submitted input within the active agent and repository only.
for(const min of [false,true]){
 const disk=new Map(),p=session({getItem:k=>disk.get(k),setItem:(k,v)=>disk.set(k,v)});
 p.state.min=min;
 const send=(...keys)=>keys.forEach(k=>p.key(k));
 const show=()=>p.grid().map(r=>r.map(c=>c[0]).join('')).join('\n');
 const v=()=>current(p.state),matches=()=>p.state.inputSearch.items.map(e=>e.text);
 const long='Check '+ 'X'.repeat(146)+' archive';
 assert.equal(long.length,160);
 send('configured','y','search','Enter');assert(show().includes('No inputs yet'));send('Escape');
 send('write:'+long,'Enter','write:Review archive','Enter','slashDemo','filter:rename Archive notes','Enter',
  'write:Original text','ArrowLeft','search',...'ARCHIVE');
 const saved=JSON.stringify([...disk]);
 assert.deepEqual(matches(),['/rename Archive notes','Review archive',long]);assert(show().includes('3 matches'));
 send('search','search');assert.equal(p.state.inputSearch.index,2);assert(show().split('\n')[10].includes('archive'));
 send('Enter');assert.equal(p.state.recall.items[p.state.recall.index].text,long);
 assert.equal(v().queue.length,1);send('Escape');assert.equal(v().cursor,12);assert.equal(v().draft,'Original text');
 send('search','findInput:'+long);assert(show().includes('1 match'));
 send('findInput:zzz','Enter','Ctrl+Enter');assert(show().includes('No matching inputs'));
 send('findInput:archive','ArrowDown','Enter','Enter');assert.equal(v().queue.at(-1),'Review archive');
 assert.equal(v().queue.length,2);assert.equal(v().draft,'Original text');
 assert(!saved.includes('Original text'));assert(!JSON.stringify([...disk]).includes('zzz'));
 send('search','findInput:notes','ArrowRight');assert.equal(p.state.term,'rename Archive notes');send('Escape');
 send('search','findInput:archive','F8');assert(show().includes('All commands'));send('Escape');assert.equal(matches().length,4);
 send('Escape','switchAgent','search','findInput:archive');assert.equal(matches().length,0);
 send('Escape','switchAgent','reset','F2','query:glyphs','Enter','search','findInput:archive');
 assert.equal(matches().length,0);send('Escape','F2','query:Linux release','Enter','search','findInput:archive');
 assert.equal(matches().length,4);send('findInput:','End');assert.equal(p.state.inputSearch.index,matches().length-1);
 send('Home','PageDown');assert.equal(p.state.inputSearch.index,5);send('PageUp');assert.equal(p.state.inputSearch.index,0);
 send('Escape','write:archive','ArrowUp','search');assert.equal(matches().length,4);
 send('Escape','write:','search','findInput:review','ArrowRight');assert.equal(v().draft,'Review archive');
 console.log('Input search passed',min?'Minimal':'Pulse')
}

// Ctrl+R requires every word in one input. Prefix recall stays literal.
for(const min of [false,true]){
 const p=session(),send=(...keys)=>keys.forEach(k=>p.key(k));
 p.state.min=min;
 const a='Fix the CSV export tests on Linux',b='Linux logs for CSV and csv',cmd='/rename Linux CSV';
 const matches=q=>{send('findInput:'+q);return p.state.inputSearch.items.map(e=>e.text)};
 send('configured','y','write:'+a,'Enter','write:CSV on macOS','Enter','write:Linux only','Enter',
  'write:'+b,'Enter','slashDemo','filter:rename Linux CSV','Enter','write:csv linux','ArrowUp');
 assert.equal(p.state.recall.items.length,0);
 send('search');assert.deepEqual(p.state.inputSearch.items.map(e=>e.text),[cmd,b,a]);
 for(const query of ['linux csv','CSV Linux','  csV    linuX  ','lin csv csv','cs linux'])assert.deepEqual(matches(query),[cmd,b,a]);
 assert.deepEqual(matches('csv /ren'),[cmd]);assert.deepEqual(matches('linux macOS'),[]);
 assert.deepEqual(matches('csvlnx'),[]);assert.equal(matches('   ').length,5);
 matches('csv linux');send('ArrowDown');
 const marks=(y,x,n,selected=false)=>p.grid()[y].slice(x,x+n).map(c=>(selected?c[2]:c[1])===3?c[0]:'').join('');
 assert.equal(marks(9,17,b.length,true),'LinuxCSVcsv');assert.equal(marks(14,7,b.length),'LinuxCSVcsv');
 send('Enter');assert.equal(marks(20,6,b.length),'LinuxCSVcsv');send('Escape');
 assert.equal(current(p.state).draft,'csv linux');
 const wrapped='Check CSV '+ 'x'.repeat(51)+'Linux';
 send('write:'+wrapped,'Enter','search');assert.equal(matches('linux csv')[0],wrapped);
 assert.equal(marks(13,7,63)+marks(14,7,63),'CSVLinux');
 console.log('Any-order input search passed',min?'Minimal':'Pulse')
}

// A single removal affects only the selected occurrence, including in older
// unnumbered files. No text is written for samples or memory-only inputs.
for(const min of [false,true]){
 const disk=new Map();let blocked=false;
 const store={getItem:k=>disk.get(k),setItem:(k,v)=>{if(blocked)throw Error('read only');disk.set(k,v)}};
 let p;
 const launch=()=>{p=session(store);p.state.min=min};
 const send=(...keys)=>keys.forEach(k=>p.key(k));
 const repo=()=>repository(p.state),input=()=>repo().inputs.map(e=>e.text);
 const show=()=>p.grid().map(row=>row.map(c=>c[0]).join('')).join('\n');
 const data=()=>JSON.parse(disk.get(repo().storageKey));
 const saved=()=>data().entries.map(e=>e.text);
 launch();
 const sample='Fix quoting in exported reports.';
 const old=['Check 17','Review 24','Check 17'];
 disk.set(repo().storageKey,JSON.stringify({enabled:true,entries:old.map(text=>({text,command:false}))}));
 launch();send('write:Keep this draft','ArrowLeft','search','findInput:check 17','Delete');
 assert.deepEqual(saved(),old.slice(0,2));assert(show().includes('Ctrl+Z Undo'));
 assert.equal(p.state.inputSearch.query,'check 17');assert.equal(p.state.inputSearch.items.length,1);
 send('undoInput');assert.deepEqual(saved(),old);assert(show().includes('Input restored'));
 send('ArrowDown','Delete');assert.deepEqual(saved(),old.slice(1));
 send('Delete');assert.deepEqual(saved(),['Review 24']);assert(show().includes('No matching inputs'));
 send('undoInput','undoInput');assert.deepEqual(saved(),old);
 send('findInput:Review 24','Delete');assert(!disk.get(repo().storageKey).includes('Review 24'));
 p.state.inputUndos.at(-1).until=Date.now()-1;p.advance();send('undoInput');
 assert(!show().includes('Ctrl+Z'));assert(!input().includes('Review 24'));assert.equal(p.state.inputUndos.length,0);
 send('Escape');assert.equal(current(p.state).draft,'Keep this draft');assert.equal(current(p.state).cursor,14);
 launch();assert.equal(input().filter(t=>t==='Check 17').length,2);assert(!input().includes('Review 24'));
 send('search','findInput:'+sample,'Delete');assert(!input().includes(sample));
 launch();assert(!input().includes(sample));assert(p.state.list.some(v=>v.turns.some(turn=>turn[0]===sample)));
 send('write:Verify records','Enter','write:Queue this','Enter','write:Preserve draft','slashDemo','filter:recall off','Enter');
 assert(!repo().saving);const v=current(p.state),turns=JSON.stringify(v.turns);
 send('write:Only in memory','Enter','search','findInput:only in memory','Delete','undoInput');
 assert(!JSON.stringify([...disk]).includes('Only in memory'));
 send('findInput:queue this','Delete');assert(!saved().includes('Queue this'));assert.equal(v.queue[0],'Queue this');
 send('Escape','write:Preserve draft','F8','filter:clear input','Enter','Enter');
 assert(show().includes('Clear input history?'));assert(saved().includes('Verify records'));
 send('Escape');assert(!show().includes('Clear input history?'));
 send('slashDemo','filter:clearhistory','Enter','y');assert.deepEqual(input(),[]);assert.deepEqual(saved(),[]);
 assert(!data().enabled);assert.equal(v.draft,'Preserve draft');assert.equal(v.queue[0],'Queue this');
 assert.equal(JSON.stringify(v.turns),turns);send('search','undoInput');assert.equal(p.state.inputSearch.items.length,0);
 launch();assert(!repo().saving);assert.equal(input().length,0);
 send('switchAgent');assert(input().length);send('switchAgent','F2','query:glyphs','Enter');assert(input().length);
 send('write:Verify other','Enter','search','findInput:Verify other');blocked=true;send('Delete');
 assert(show().includes('Could not remove'));assert(saved().includes('Verify other'));assert(input().includes('Verify other'));
 send('Escape','slashDemo','filter:clearhistory','Enter','y');assert(show().includes('Could not clear'));
 console.log('History removal passed',min?'Minimal':'Pulse')
}

// The rendered grid and raw input must agree across both adapters.
for(const min of [false,true]){
 const disk=new Map(),store={drafts:true,getItem:k=>disk.get(k),setItem:(k,v)=>disk.set(k,v)};
 let p;
 const launch=()=>{p=session(store);p.state.min=min};
 const send=(...keys)=>keys.forEach(k=>p.key(k)),v=()=>current(p.state);
 const show=()=>p.grid().map(row=>{assert.equal(row.length,76);return row.map(c=>c[0]).join('')}).join('\n');
 const has=t=>assert(show().includes(t),'Missing '+t+' in\n'+show());
 launch();send('write:abcdefgh','newline',...'xy','ArrowUp');assert.equal(v().cursor,2);assert(!p.state.recall);
 send('ArrowUp');assert(p.state.recall);send('Escape','ArrowDown');assert.equal(v().cursor,11);
 send('write:'+'x'.repeat(102),'ArrowUp');assert.equal(v().cursor,52);send('ArrowDown');assert.equal(v().cursor,102);
 send('write:one two three','wordLeft','killWord');assert.equal(v().draft,'one three');send('yank','Home','killRight');
 assert.equal(v().draft,'');send('yank','undoText','redoText');assert.equal(v().draft,'one two three');
 send('write:','paste:/exit\n@README\n');assert.equal(v().draft,'/exit\n@README\n');assert.equal(p.state.overlay,'');assert(!v().turns.length);
 send('undoText','paste:1\n2\n3\n4\n5');assert.equal(v().folds.length,0);send('undoText','paste:'+'a'.repeat(500));assert.equal(v().folds.length,0);
 send('undoText','paste:'+'b'.repeat(501));has('[Pasted 501 chars]');send('Backspace');assert.equal(v().draft,'');
 const log=Array.from({length:300},(_,i)=>'row '+i+' · export log').join('\n');
 send('write:Check export','newline','paste:'+log);has('[Pasted 300 lines]');has('tokens');
 send('prefix','p');has('Edit paste');send('docEnd','!','Escape');assert.equal(v().draft,'Check export\n'+log);
 send('chip:0','docEnd','!','saveEditor');assert.equal(v().draft,'Check export\n'+log+'!');has('[Pasted 300 lines]');
 const original=v().draft,id=v().id;
 send('newSession','write:Second draft','newline','3');
 const second=v().id;launch();assert.equal(v().id,second);assert.equal(v().draft,'Second draft\n3');
 assert.equal(p.state.list.find(x=>x.id===id).draft,original);
 send('switchAgent');assert.equal(v().draft,'');send('switchAgent','F2','query:New session','Home','Enter');
 assert.equal(v().id,id);has('[Pasted 300 lines]');
 send('Enter');assert.equal(v().turns[0][0],original);assert.equal(v().draft,'');has('more lines');
 send('prefix','t','End');has('row 299');send('Escape','paste:  literal\n  queued  ','Enter','paste:steer\nnow','Ctrl+Enter');
 assert.equal(v().queue[0],'  literal\n  queued  ');assert.equal(v().job.steers[0],'steer\nnow');
 send('search','findInput:export row');has('1 match');send('Escape','editor',...'line 1','Enter',...'line 2','editor');
 assert.equal(v().draft,'line 1\nline 2');send('editor','!');launch();assert.equal(v().draft,'line 1\nline 2!');
 send('write:','paste:'+'Z'.repeat(740000));has('Context limit near');send('Enter');assert.equal(v().turns[0][0].length,740000);
 send('search','findInput:ZZZ');has('1 match');send('Escape');
 launch();assert.equal(v().draft,'');send('ArrowUp');has('ZZZZ');send('Escape');
 const blocked=session({drafts:true,getItem:()=>null,setItem(){throw Error('quota')}});
 blocked.key('paste:No disk');assert(blocked.state.draftIssue);assert.equal(current(blocked.state).draft,'No disk');
 console.log('Multiline composer passed',min?'Minimal':'Pulse')
}

// Project files, selections and immutable per-submission attachments.
for(const min of [false,true]){
 const disk=new Map(),store={drafts:true,getItem:k=>disk.get(k),setItem:(k,v)=>disk.set(k,v)};
 let p;
 const launch=()=>{p=session(store);p.state.min=min;p.state.graphics=false};
 const v=()=>current(p.state);
 const show=()=>p.grid().map(row=>{assert.equal(row.length,76);return row.map(c=>c[0]).join('')}).join('\n');
 const has=t=>assert(show().includes(t),'Missing '+t+' in\n'+show());
 const send=(...keys)=>keys.forEach(k=>{p.key(k);show()});
 const find=q=>send('@','fileInput:'+q);
 launch();
 send(...'owner@example.org ');assert.equal(v().draft,'owner@example.org ');
 find('rptcsv');send('Enter');assert.equal(v().draft,'owner@example.org @src/report/csv.rs ');
 find('CSVguide');send('Enter');assert(v().draft.endsWith('@"docs/CSV guide.md" '));
 send('write:Check this ');find('src/');send('ArrowRight');assert.equal(p.state.picker.dir,'src/');
 send('ArrowLeft','fileInput:src/','Enter');assert.equal(v().draft,'Check this @src/ ');
 find('export.log');has('No matching');send('!');has('target/debug/export.log');send('Escape');
 find('export.log');has('No matching');send('Escape','prefix','i');find('#write_record');has('Symbols need zexplore');
 send('fileInput:csv.rs');has('Filesystem');has('src/report/csv.rs');
 send('prefix','i','fileInput:#write_record');has('write_record');send('Enter');assert(v().draft.endsWith('@src/report/csv.rs:10-20 '));
 find('src/main.rs:42-87');send('Tab');assert.equal(v().files[0].body.split('\n').length,46);assert.equal(p.state.overlay,'files');
 send('Tab');has('Already attached');send('fileInput:src/main.rs:999','Tab');has('Invalid line range');
 send('fileInput:export.bin','Tab');has('Reference only');assert.equal(v().files.length,1);
 send('fileInput:rptcsv',' ',...Array(9).fill('ArrowDown'),'v',...Array(10).fill('ArrowDown'));has('Lines 10–20');
 send('Tab','Escape');assert.deepEqual(v().files[1].range,[10,20]);assert(v().files[1].body.startsWith('    pub fn write_record'));
 send('prefix','f');has('Draft attachments');send('Delete','Escape');assert.equal(v().files.length,1);
 send('prefix','c');launch();assert.equal(v().files[0].version,1);
 send('Enter');has('File changed');send('r');assert.equal(v().job.files[0].version,2);
 find('customers');send('Tab');has('Large attachment');send('ArrowDown','Enter','ArrowDown','Tab','Escape','Enter');
 assert.deepEqual(v().queueFiles[0][0].range,[1,2]);
 find('#quote_field');send('Tab','Escape','Ctrl+Enter');assert.deepEqual(v().job.steerFiles[0][0].range,[23,31]);
 send('prefix','e');assert.deepEqual(v().files[0].range,[1,2]);send('prefix','c','Enter','k');assert.equal(v().queueFiles[0][0].version,1);
 disk.clear();launch();
 find('customers');send('Tab','Enter');assert.equal(v().draft,'@tests/fixtures/customers.csv ');
 find('customers');send('Tab','End','Enter','Escape');assert(v().files[0].tokens>4000);
 send('removeFile','@','~',...'123','Enter');has('123 limit');send('Escape');launch();
 find('csv.rs');has('123 limit');send('Tab');has('Large attachment');send('Escape','Escape');
 const dropped={path:'receipt.txt',kind:'text',body:'one',version:1,root:v().root,origin:'drop'};
 const drop=f=>send('importFiles:'+JSON.stringify([f]));
 drop(dropped);assert.equal(v().files[0].body,'one');drop({...dropped,body:'two'});has('File changed');send('r');
 launch();send('Enter');has('Local snapshot needs review');send('k');assert.equal(v().job.files[0].body,'two');
 assert(![...disk.values()].some(t=>t.includes('"body":"two"')));
 console.log('File picker, attachment snapshots, recovery, queue and steer passed',min?'Minimal':'Pulse')
}

const {ruleFor,commandRows}=new Function(src+'; return {ruleFor,commandRows}')();
for(const min of [false,true]){
 const disk=new Map(),exports=[],store={drafts:true,getItem:k=>disk.get(k),setItem:(k,v)=>disk.set(k,v),writeAudit:(name,t)=>exports.push(JSON.parse(t))};
 let p;
 const reset=()=>{p=session(store);p.state.min=min;p.state.graphics=false};
 const s=()=>p.state,v=()=>current(s()),show=()=>p.grid().map(row=>{assert.equal(row.length,76);return row.map(c=>c[0]).join('')}).join('\n');
 const has=t=>assert(show().includes(t),'Missing '+t+' in\n'+show());
 const send=(...keys)=>keys.forEach(k=>{p.key(k);show()});
 const step=n=>{while(n--)p.advance();show()};
 reset();send(...'/permissions','Enter');has('Permissions');has('Enforcing');send(' ','p');has('Policy sources');
 send('Escape','Escape','ArrowDown','Enter','write:Fix it','Enter','finishDemo');has('No edits');
 assert(v().audit.every(e=>!['Edit','Run'].includes(e.action)));
 send('permission','ArrowDown','Enter','Enter');has('Expand permissions');assert.equal(v().permission,1);
 send('Escape','Enter','Y');assert.equal(v().permission,2);
 send('write:Secret demo prompt','Enter');step(26);
 assert.equal(v().job.automatic,true);assert(!s().waiting);assert(!show().includes('Auto edit'));
 send('prefix','n','prefix','n');has('×2');assert.equal(v().audit.filter(e=>e.action==='Connect'&&e.result==='Blocked').length,2);
 send('prefix','x');has('Project · Tool network blocked');send('Escape','finishDemo');has('24 export tests passed');
 assert(commandRows(s()).some(r=>r.cmd.includes('offline')));
 send('F4','Enter');has('No inherited grants');send('Escape','Escape','F8','filter:export audit','Enter');has('Export audit log');
 send('Enter');has('zrig-decisions-');assert.equal(exports.length,1);
 assert.deepEqual(exports[0].decisions,v().audit);assert(!JSON.stringify(exports).includes('Secret demo prompt'));
 assert(v().audit.some(e=>e.actor==='Review'&&e.action==='Read'));
 send('Escape',...'/decisions','Enter');has('Decisions');send('End','Enter');has('Decision #1');send('Escape','Escape');
 send('permission','ArrowUp','ArrowUp','Enter');assert.equal(v().permission,0);
 send('write:Fix CSV','Enter','finishDemo','Tab',' ','ArrowLeft','ArrowLeft','Enter');assert(v().grant);
 assert.equal(ruleFor(s(),v(),'Review','Edit','src/report/csv.rs')[0],'Ask');
 assert.equal(ruleFor(s(),v(),s().identity,'Edit','src/report/csv.rs')[0],'Allowed');
 assert.equal(ruleFor(s(),v(),s().identity,'Edit','../other')[0],'Blocked');
 send('finishDemo','write:Fix again','Enter');step(25);assert.equal(v().job.approval,'Session permission');
 send('permission','g','Enter');has('Decision #');send('Escape','r','Escape');assert(v().grant);
 send('r','y');has('Grant revoked');assert(!v().grant);
 send('Escape','Escape','finishDemo','write:Fix another','Enter','finishDemo');has('Tab Review');
 send('Tab',' ','ArrowLeft','ArrowLeft','Enter','finishDemo');assert(v().grant);
 const sid=v().id;send('newSession');assert(!v().grant);assert(!v().permission);
 reset();send('continueDemo');assert.equal(v().id,sid);assert(!v().grant);assert.equal(v().permission,0);
 send('permission','ArrowUp','Enter','y');assert.equal(v().permission,2);
 reset();assert(!v().permission);send('continueDemo');assert.equal(v().permission,2);assert(!v().grant);
 send('prefix','b');has('Missing dependency');has('Needs you');send('Tab');has('Supply cache');
 send('Escape','prefix','z');has('Reduced');send('prefix','z');has('Execution paused');
 const tick=v().job.clock;step(50);send('finishDemo');assert.equal(v().job.clock,tick);
 send('prefix','z','Tab','c');step(40);assert(v().job.clock>tick);
 send('cageLost');const locked=v().job.clock;step(150);assert.equal(v().job.clock,locked);
 send('cageRestore','finishDemo');has('24 export tests passed');
 send('cacheDemo','Tab','s');has('Tests skipped');
 send('permission','ArrowUp','Enter');assert.equal(v().permission,1);
 send('cageReduced','write:Only plan','Enter');step(25);has('No edits');
 send('cageLost','write:Preserve','Enter');has('Paused');assert.equal(v().draft,'Preserve');
 send('z','Escape','Escape','newSession');assert(!v().permission);
 console.log('Sandbox, grants, audit, loss, retries and restart passed',min?'Minimal':'Pulse')
}
// Settings, configuration, trust and live session boundaries.
{
 const {session,current,readPrefs,prefValue,prefSource,patchPref,prefByKey,commands,commitPref,sanitizePrefs}=new Function(src+';return {session,current,readPrefs,prefValue,prefSource,patchPref,prefByKey,commands,commitPref,sanitizePrefs}')();
 const compact='context.autocompact';
 const raw='# keep me\r\n[context]\r\nwarning = 80 # high\r\nfuture = true\r\n';
 assert.equal(readPrefs(raw).warnings.length,1);
 assert.match(readPrefs('context.autocompactt = "manual"').warnings[0],/Try context.autocompact/);
 for(const invalid of ['[context]\nwarning=999','foo = [1]','context.warning = 80\ncontext.warning = 82','[models]\napi_key="demo"','[permissions]\nmode="auto"','foo=true\nfoo.bar=false','constructor=true\nconstructor=true']){
  assert.ok(readPrefs(invalid).errors.length,invalid)
 }
 assert.equal(readPrefs('models.model = "gemini-pro"','project').entries.length,0);
 assert.equal(readPrefs('permissions.mode = "plan"','policy').errors.length,0);
 assert.equal(readPrefs('permissions.mode = "auto"','policy').errors.length,1);
 for(const minimal of [false,true]){
  const files={user:raw,project:'context.warning=76\noutput.wrap=false',policy:''},last={},saved=new Map();
  let writeCount=0,exported;
  const io={trusted:false,cli:minimal?['appearance.style=minimal']:[],paths:['personal','project','policy'],
   read(k){return k==='project'&&!this.trusted?'':files[k]},
   write(text,old){assert.equal(old,files.user);files.user=text;writeCount++},
   remember(k,t){last[k]=t},last:k=>last[k],export:(name,t)=>{exported=t}};
  const store={prefs:io,getItem:k=>saved.get(k)??null,setItem:(k,v)=>saved.set(k,v)};
  const p=session(store),s=()=>p.state,v=()=>current(s()),value=k=>prefValue(v(),k),source=k=>prefSource(v(),k);
  const send=(...keys)=>{for(const k of keys){p.key(k);const grid=p.grid();assert.equal(grid.length,24);assert(grid.every(r=>r.length===76))}};
  const slash=cmd=>send('slashDemo','filter:'+cmd,'Enter');
  const rendered=()=>p.grid().map(row=>row.map(c=>c[0]).join('')).join('\n');
  const has=t=>assert(rendered().includes(t),t+'\n'+rendered());
  assert.equal(s().min,minimal);assert.equal(value('output.wrap'),true);
  assert.equal(patchPref(raw,s(),v(),prefByKey.get('context.warning'),'user',85),raw.replace('80','85'));
  assert(!last.user.includes('future')&&!last.user.includes('keep me'));
  send('configured');assert(!io.trusted);send('y');assert(io.trusted);
  assert.equal(value('output.wrap'),false);assert.equal(source('output.wrap'),'project');
  assert.equal(value('context.warning'),80);assert.equal(source('context.warning'),'user');
  send('switchAgent','write:Test the release','Enter');const running=v();send('switchAgent');
  slash('settings compact');has('Autocompact');
  send('Enter','ArrowDown','Enter','ArrowDown','Enter');has('Saved');
  assert.equal(value(compact),'Ask first');assert.equal(source(compact),'agent');
  assert(files.user.startsWith(raw));assert.equal(writeCount,1);
  send('Tab',' ');has('Why Ask first');send('Delete');has('After reset');send('Escape','Escape','Escape');
  assert.equal(value(compact),'Ask first');
  slash('set context.autocompact manual');send('ArrowDown','Enter','Escape');
  assert.equal(value(compact),'Ask first');assert.equal(writeCount,2);
  send('switchAgent');assert.equal(v(),running);assert.equal(value(compact),'Auto');assert.equal(v().job.state,'running');
  send('newSession');assert.equal(value(compact),'Manual');assert.equal(source(compact),'repo');
  send('switchAgent');slash('settings compact');send('Space','Delete','Enter','Escape');
  assert.equal(value(compact),'Manual');assert.equal(source(compact),'repo');
  slash('set context.autocompact auto');send('Home','Enter','Escape');assert.equal(source(compact),'session');
  const currentText=files.user;
  assert(!currentText.includes('"auto"'));
  slash('set context.warning 500');has('Invalid value');send('Escape','Escape');assert.equal(files.user,currentText);
  slash('set plugins.cargo.enabled off');send('Enter');has('Review change');send('Enter');assert(value('plugins.cargo.enabled'));send('y','Escape');
  assert(!value('plugins.cargo.enabled'));assert(!commands(s()).some(c=>c[1]==='replay'));
  slash('set subagents.concurrency 1');send('Enter','Escape','write:Check CSV','Enter');
  assert.equal(v().job.concurrency,1);
  const valid=files.user;files.user+='\n[tools]\nindex = false\n';p.watch();
  assert(s().config.pending);assert(!s().indexOff);assert(!s().policyHold);
  assert.throws(()=>commitPref(s(),prefByKey.get('context.warning'),'user',88),/File changed/);
  slash('config check');has('Unknown key');send('Escape');slash('config reload');has('Review reload');
  files.user+='\n# changed again\n';send('Enter');has('Files changed again');send('Enter','Escape');
  assert(s().indexOff);assert.equal(source(compact),'session');
  files.policy='permissions.mode = "auto"';p.watch();assert(s().policyHold);
  const tick=v().job.clock,otherTick=running.job.clock;p.advance();assert.equal(v().job.clock,tick);assert.equal(running.job.clock,otherTick);
  files.policy='';p.watch();assert(!s().policyHold);
  files.policy='permissions.mode = "plan"';p.watch();send('configReload');has('Confirm reload');send('y','Escape');
  assert(!s().policyHold);assert.equal(v().permission,1);assert.equal(v().job.state,'stopped');assert.equal(running.job.state,'stopped');
  assert.equal(prefSource(running,'permissions.mode'),'policy');
  assert(!sanitizePrefs(v()).includes('permissions'));
  slash('config export');send('Enter','Escape');assert.equal(readPrefs(exported).errors.length,0);
  assert(!/rig-lead|future|plugins|auto(compact)? = "auto"|permissions/.test(exported));
  files.user='[context]\nwarning=299';const restart=session(store);assert.equal(prefValue(current(restart.state),'context.warning'),80);assert(restart.state.config.errors.length);
  files.user=valid;files.policy='';const clean=session(store);assert.equal(prefValue(current(clean.state),compact),'Manual');
  console.log('Settings, scopes, TOML, reload and policy across agents passed',minimal?'Minimal':'Pulse')
 }
}

{
const {session,current,extUsage,extDefs,extAccess,readPrefs,prefValue,commands}=new Function(src+';return {session,current,extUsage,extDefs,extAccess,readPrefs,prefValue,commands}')();
for(const minimal of [false,true]){
 const p=session(),s=()=>p.state,v=()=>current(s()),x=()=>v().ext,b=()=>s().extPanel?.view;
 s().min=minimal;
 function screen(){const grid=p.grid();assert(grid.length===24&&grid.every(r=>r.length===76));return grid.map(r=>r.map(c=>c[0]).join('')).join('\n')}
 const send=(...keys)=>keys.forEach(k=>{p.key(k);screen()});
 const slash=q=>send('slashDemo','filter:'+q,'Enter');
 const has=t=>assert(screen().includes(t),'Expected '+t+'\n'+screen());
 const tick=n=>{while(n--)p.advance();screen()};
 send('write:Keep this draft','F8','filter:plugins','Enter');has('Plugins & MCP');has('Cargo');send('Tab');has('Release notes');send('Tab');has('MCP servers');send('Tab');has('Linear');send('Tab',...'git','Enter');has('3 of 18');
 send('Enter','ArrowDown','ArrowDown');has('create_issue');assert.equal(extUsage(v()).total,0);
 send('Space');has('Why Ask?');send('Escape');has('GitHub  /  Tools');
 send('R');has('Approval request');send('Enter');assert(x().pending);send('Space');has('"title"');send('Escape','Escape','Escape','Escape');has('Tab Review');send('Tab');has('Approval request');send('ArrowRight','Enter');assert(!x().pending);assert.equal(v().audit.at(-1).result,'Denied');
 assert.equal(v().draft,'Keep this draft');
 slash('mcp issue');has('Create an issue');send('ArrowLeft','Enter');has('Result');assert.equal(x().calls.length,1);
 send('d');has('Decision #');send('Escape','F5');has('github.create_issue');send('Enter');has('Simulated external write');send('F6');has('X MCP');send('x');has('Loaded definitions');send('Escape');
 slash('mcp interrupt');send('ArrowLeft','Enter');has('Outcome unknown');const n=x().calls.length;tick(100);assert.equal(x().calls.length,n);send('Escape','Escape');
 slash('mcp drop');has('Retrying');tick(8);assert(x().connections.github.logs[0].includes('Transient'));tick(16);assert.equal(x().calls.length,n+1);send('Escape','Escape');
 slash('mcp docs');has('Only a summary');assert(x().calls[0].full>x().calls[0].count);const defs=extUsage(v()).defs;send('Escape','Escape');slash('mcp docs');assert.equal(extUsage(v()).defs,defs);
 send('Enter');has('Section 90');send('Escape','Escape');
 slash('mcp linear');has('Sign in');send('Enter','y');has('Signed in');send('Escape','Escape');slash('mcp expire');has('Sign in');
 send('Escape','Escape');slash('mcp change');has('Review source');send('Escape','Escape');slash('mcp issue');has('Tool unavailable');send('Enter','Enter','y');has('Source reviewed');
 send('Escape','Escape');slash('mcp project');has('Review source');send('y');has('Project tools');send('Escape','Escape');
 slash('mcp import');send('Enter','y');has('Imported 1');assert(x().connections.tracker.added);assert(!x().connections.manual?.added);send('Escape');
 slash('plugins add');send('Enter','y');has('Build summary');send('Escape','Escape');slash('local.usage');has('Build summary');send('Escape','Escape');
 slash('plugins update');send('y');has('Updated to 1.1');send('Escape','Escape');
 slash('plugins add');send('ArrowDown','Enter','y');has('Release notes');send('Escape','Escape');slash('notes');assert(v().draft.includes('Draft release notes'));
 send('newSession','@',...'mcp/docs');has('csv.md');send('Tab','Escape');assert.equal(v().files[0].origin,'mcp');
 slash('docreview');assert(v().draft.includes('@mcp/docs'));
 send('newSession');slash('mcp github');send('Enter','Enter');has('get_issue');send('Home','Enter','Enter','y');assert.equal(prefValue(v(),'mcp.github.tools.get_issue'),'Hidden');
 send('R');has('Tool unavailable');send('Escape','Escape','Escape','Escape');
 send('newSession','write:Check CSV','Enter');tick(45);send('F4','Enter','m');has('MCP servers');send(...'github','Enter','Enter','ArrowDown','ArrowDown','R');has('Tool unavailable');
 send('switchAgent');assert.equal(extUsage(v()).total,0);send('switchAgent','Escape','Escape','Escape','Escape');
 slash('mcp issue');has('Approval request');const clock=v().job.clock;tick(6);assert.equal(v().job.clock,clock);send('ArrowRight','Enter');
 assert(!readPrefs('mcp.github.tools.create_issue="hidden"','policy').errors.length);
 assert(readPrefs('mcp.github.tools.create_issue="allowed"','policy').errors.length);
 console.log('Plugins, scoped tools, F4/F5/F6, consent, retry, resources, lifecycle passed',minimal?'Minimal':'Pulse')
}

}
{
 const {session,current,extDefs,extUsage,extMenu,readPrefs}=new Function(src+';return {session,current,extDefs,extUsage,extMenu,readPrefs}')();
 const examples=read('README.md').split('```toml\n').slice(1).map(t=>t.split('```')[0]);
 for(const eg of examples)assert.deepEqual(readPrefs(eg).errors,[]);
 const make=(policy='')=>{
  const store={getItem:()=>null,setItem:()=>{},prefs:{read:k=>k==='policy'?policy:'',write:()=>{}}};
  const p=session(store),s=p.state,v=current(s);
  const send=(...args)=>{for(const k of args){p.key(k);p.grid()}};
  return {p,s,v,send}
 };
 {
  const {s,v,send}=make('mcp.github.tools.create_issue="hidden"');
  send('extDemo:issue');assert(!v.ext.pending);assert.equal(v.audit.at(-1).result,'Blocked');
  send('extDemo:github','Enter','ArrowDown','ArrowDown','Space');assert.equal(s.settings.page,'source');
  assert.equal(v.settings.policy['mcp.github.tools.create_issue'],'Hidden')
 }
 {
  const {s,v,send}=make();
  send('permission','ArrowDown','Enter','extDemo:issue');assert.equal(v.permission,1);assert(!v.ext.pending);
  send('show','Escape','Escape','Escape','permission','ArrowUp','Enter','y');
  send('extDemo:capabilities');assert.equal(s.extPanel.view.page,'trust');send('y','extDemo:issue');assert(v.ext.pending);
  send('extDemo:change');assert(!v.ext.pending);send('extDemo:issue');assert.equal(s.extPanel.view.page,'blocked');
  send('extDemo:executable');assert(!v.ext.connections.zc.trust);send('y');assert(v.ext.connections.zc.trust)
 }
 {
  const {s,p,v,send}=make();
  send('extDemo:drop','ArrowDown','Enter');for(let i=0;i<30;i++)p.advance();
  assert.equal(v.ext.calls.length,0);assert.equal(v.ext.connections.github.disconnected,true)
 }
 {
  const {s,v,send}=make();send('extDemo:import','Enter','ArrowDown','Enter','y',...'track','Enter','Enter','y');assert(v.ext.connections.tracker.trust);
  send('extDemo:search','extDemo:docs','extDemo:search','extDemo:search','extDemo:docs','F5','ArrowDown','ArrowDown','ArrowDown','ArrowDown','Enter');
  assert.equal(v.ext.calls.length,5);assert(extUsage(v).total>0)
 }
 console.log('MCP policy, trust, disconnect and multi-result checks passed')
}
{
 const {session,current,kbPlan,kbSources,prefByKey,commitPref,captureSummary}=new Function(src+';return {session,current,kbPlan,kbSources,prefByKey,commitPref,captureSummary}')();
 for(const minimal of [false,true]){
  const d=new Map(),store={getItem:k=>d.get(k),setItem:(k,v)=>d.set(k,v),knowledge:{read:k=>d.get(k)||'',write(k,v,old){assert.equal(this.read(k),old);d.set(k,v)}}};
  let p=session(store);p.state.min=minimal;
  const s=()=>p.state,v=()=>current(s()),plan=()=>kbPlan(s());
  const show=()=>p.grid().map(r=>{assert.equal(r.length,76);return r.map(c=>c[0]).join('')}).join('\n');
  const has=t=>assert(show().includes(t),t+'\n'+show());
  const send=(...ks)=>ks.forEach(k=>{p.key(k);show()});
  const slash=t=>send('slashDemo','filter:'+t,'Enter');
  const mem=t=>plan().memory.some(a=>a.text.includes(t));
  const pref=(key,val)=>commitPref(s(),prefByKey.get(key),'session',val);
  send('write:Review the CSV export tests.','Enter','write:Leave this draft');
  assert(plan().skills.some(a=>a.used));assert(plan().memory.find(a=>a.id==='csv').used);
  slash('skills');has('On demand');send('ArrowDown','Enter','f');has('references/checklist');send('Escape','d','Enter');assert(!plan().skills.find(a=>a.id==='review-exports').used);
  send('Escape');assert.equal(v().draft,'Leave this draft');
  slash('skills review-exports');send('Enter','d','Enter','Escape');
  slash('skill review-exports');assert(plan().skills.find(a=>a.id==='review-exports').used);
  slash('instructions');has('Report tests');send('!');has('Combined instructions');send('Escape','Escape');
  slash('instructions CLAUDE');send('Enter','a','y');has('Saved');assert(plan().warnings.some(a=>a.includes('Conflict')));send('Escape');
  slash('remember Keep Linux export jobs on spark');has('Remember this?');send('Enter','Escape');assert(mem('spark'));
  slash('remember Report builds use farpoint');send('ArrowDown','Enter','Escape');
  slash('remember Only this temporary note');send('End','Enter','Escape');
  send('switchAgent');assert(!mem('spark'));assert(mem('farpoint'));assert(!mem('temporary note'));send('switchAgent');
  captureSummary(v(),'Demo','Manual');assert(plan().memory.find(a=>a.id==='csv').used);send('task');assert(!plan().skills.some(a=>a.used));assert(!plan().memory.some(a=>a.used));
  p=session(store);p.state.min=minimal;assert(mem('spark'));assert(!mem('temporary note'));
  slash('memory spark');send('Enter','e',...' updated','Enter','y','Escape');assert(mem('spark updated'));
  slash('forget spark');has('Forget this memory?');send('y','!');has('Forgot');send('Escape','Escape');assert(!mem('spark'));
  slash('remember password=do-not-store');send('Enter');has('Possible credential');send('Escape');assert(![...d.values()].join('').includes('do-not-store'));
  slash('skill create');send('kbSave','y','Escape');assert(plan().skills.some(a=>a.id.startsWith('workflow-')));
  send('kbDemo:update');has('Trust this skill?');send('y');assert(v().kbUpdated);
  send('newSession','write:Remember that CSV uses Linux','Enter','Enter','Escape');assert(mem('CSV uses Linux'));
  pref('memory.mode','Off');assert.equal(plan().memory.length,0);
  send('newSession');pref('memory.mode','Automatic');send('write:I prefer cargo tests on Linux','Enter');assert(mem('I prefer cargo'));
  pref('context.instructions_budget',1);pref('context.skills_budget',1);assert(plan().warnings.some(a=>a.includes('Kept in full')));assert(plan().skills.some(a=>a.state==='Omitted'));
  send('F6','g');has('Guidance total');send('Escape');has('F6  Usage');
  console.log('Knowledge, persistence, scope, lifecycle and budgets passed',minimal?'Minimal':'Pulse')
 }
}
{
 const {session,current,cxTask,cxRows,prefValue}=new Function(src+';return {session,current,cxTask,cxRows,prefValue}')();
 for(const min of [false,true]){
  const d=new Map(),store={getItem:k=>d.get(k),setItem:(k,v)=>d.set(k,v)};
  let p=session(store);p.state.min=min;
  const s=()=>p.state,v=()=>current(s()),send=(...ks)=>ks.forEach(k=>{p.key(k);p.grid()}),slash=q=>send('slashDemo','filter:'+q,'Enter');
  const step=n=>{while(n-->0)p.advance()};
  const view=()=>p.grid().map(r=>r.map(c=>c[0]).join('')).join('\n');
  const has=t=>assert(view().includes(t),t+' missing\n'+view());
  send('continueDemo','F6','Enter');has('Reclaim');assert.equal(cxRows(s()).reduce((a,b)=>a+b.n,0),58000);
  send('Enter','Enter','p');has('Pinned to task');send('d');has('Required or pinned');send('p','d');has('U Undo');send('u');assert.equal(v().pct,58);
  slash('compact Keep tests');has('Keep tests');send('f');has('Summary failed');assert.equal(v().pct,58);send('Enter','Escape');assert(v().cxPending);slash('cancelcompact');assert(!v().cxPending);assert.equal(v().pct,58);
  slash('compact Keep tests');send('Enter');step(13);assert(v().pct<58);slash('context');send('s');has('Objective');assert(v().cx.summary.includes('Keep tests'));
  send('Escape','Escape','newSession');slash('isolation');has('Explicit');send('ArrowDown','Enter');assert.equal(prefValue(v(),'sessions.isolation'),'Automatic');
  send('write:Review CSV export tests','Enter');step(140);
  assert.equal(v().job.state,'done');send('write:Investigate the startup crash','Enter');assert(cxTask(v()).auto);assert.equal(v().cx.tasks.length,2);
  send('write:Now add tests','Ctrl+Enter');assert.equal(v().cx.tasks.length,2);
  slash('task Update docs');assert(v().queue.includes('/task Update docs'));send('Escape');step(170);
  send('newSession');slash('task Review CSV tests');assert.equal(cxTask(v()).name,'Review CSV tests');step(150);
  slash('pin Keep the Linux runner');has('Keep the Linux runner');slash('tasks');has('Review CSV tests');
  p=session(store);send('continueDemo');assert.equal(cxTask(v()).name,'Review CSV tests');assert(v().cx.pins.length);
  slash('clear');send('Enter');assert.equal(v().pct,0);assert(v().turns.length);
  send('cxLong');has('164,000');send('cxFailure');has('Summary failed');send('cxAuto');assert(cxTask(v()).auto);
  console.log('Context, compaction, task boundaries and resume passed',min?'Minimal':'Pulse')
 }
}
{
 const {session,current,rtHost,rtProfile,rtPlan,rtState,rtBudget,rtFailure,choice}=new Function(src+';return {session,current,rtHost,rtProfile,rtPlan,rtState,rtBudget,rtFailure,choice}')();
 for(const minimal of [false,true]){
  const disk=new Map(),p=session({getItem:k=>disk.get(k),setItem:(k,v)=>disk.set(k,v)}),s=p.state;
  s.min=minimal;
  const v=()=>current(s),send=(...keys)=>keys.forEach(k=>{p.key(k);p.grid()}),tick=n=>{while(n-->0)p.advance()},slash=x=>send('slashDemo','filter:'+x,'Enter');
  const show=()=>p.grid().map(row=>row.map(c=>c[0]).join('')).join('\n'),has=x=>assert(show().includes(x),x+' missing\n'+show());
  assert.equal(rtProfile(v()),'Single model');
  send('F7','!');has('F7  Routing');send('p','ArrowDown','Enter');has('Review assignments');send('Enter');assert.equal(rtProfile(v()),'Balanced');
  assert.equal(rtPlan(s).pick.id,7);
  slash('providers');send('End','ArrowUp','ArrowUp','Enter','a','y');assert.equal(rtPlan(s).pick.id,8);
  slash('routing test');send('o');has('Simulated outage');assert.equal(rtPlan(s,'Explorer',12,{down:5}).pick.id,7);
  slash('profile offline');send('Enter');assert(!rtPlan(s,'Builder',12).pick);assert.equal(rtPlan(s,'Explorer',12).pick.zone,'Device');
  slash('local install');send('Enter','i');tick(5);send(' ');tick(40);assert(!rtHost(s).installed[3]);send(' ');tick(34);has('Installed');send('b');tick(34);send('r');has('Retrieval');
  slash('routingbudget');send('ArrowDown','ArrowRight');assert.equal(rtBudget(v()).cap,10);assert(!rtPlan(s,'Explorer',12).pick);
  send('rtDemo:private');has('Private data');assert(!s.rp.plan.pick);
  send('rtDemo:limit');assert.equal(s.rp.plan.pick.id,4);
  send('rtDemo:queue');has('60');send('rtDemo:explore');assert.equal(s.rp.plan.pick.id,8);
  send('rtDemo:advisor');has('Consulting');tick(13);has('round trips');send('Escape','F4','a');has('Consultations');send('Enter');has('round trips');
  slash('advise Review a second case');tick(14);send('f',...'Check quotes','Enter');tick(13);has('Prior question');slash('providers');send('d','Enter');has('Blocked');assert.equal(rtPlan(s,'Primary',2,{order:[0]}).pick,undefined);
  send('rtDemo:retry');tick(13);has('Repeated failures');rtFailure(s);assert.equal(rtBudget(v()).advice,1);
  send('rtDemo:budget');assert(!s.rp.plan.pick);send('b');has('Budget warning');
  send('rtDemo:usage','ArrowRight');has('Explorer');send('Escape','F6','r');has('Routing usage');
  send('newSession');slash('profile balanced');send('Enter','Escape','write:Review CSV tests','Enter');tick(38);assert(v().job.explorer);assert(rtState(v()).records.length>=4);
  console.log('Routing, consent, budgets, local models, advisor and usage passed',minimal?'Minimal':'Pulse');
 }
}
{
 const {session,current,choice,rtBudget}=new Function(src+';return {session,current,choice,rtBudget}')();
 for(const minimal of [false,true]){
  const disk=new Map(),store={getItem:k=>disk.get(k),setItem:(k,x)=>disk.set(k,x)};
  let p=session(store);
  const state=()=>p.state,v=()=>current(state()),send=(...keys)=>keys.forEach(k=>{p.key(k);p.grid()}),tick=n=>{while(n-->0)p.advance()},slash=x=>send('slashDemo','filter:'+x,'Enter');
  p.state.min=minimal;
  const show=()=>p.grid().map(row=>row.map(c=>c[0]).join('')).join('\n'),has=x=>assert(show().includes(x),x+' missing\n'+show());
  send('firstRun','y');has('Choose a provider');send('Enter');has('Try a prompt');assert.equal(choice(state()),0);
  send('Tab','Enter');assert(v().draft);assert(!v().turns.length);const draft=v().draft;
  slash('login google');has('Browser sign-in');send('Enter','Enter','x');has('expired');send('Escape');assert.equal(v().draft,draft);
  slash('logout');has('Disconnect account');send('y','/');has('Setup commands');send(...'login google','Enter');has('Browser sign-in');
  send('obCase:api','paste:FAKE-SAMPLE-12345','write:FAKE-SAMPLE-12345');assert(!v().draft);assert(!JSON.stringify([...disk]).includes('FAKE-SAMPLE'));
  send('Enter','Enter','ArrowDown','Enter');has('$5');send('y');assert.equal(rtBudget(v()).limit,500);
  send('obCase:ssh','q');has('Sample verification');send('Escape','Enter','Enter');has('Try a prompt');
  send('obCase:offline','Enter','Enter');assert.equal(choice(state()),7);
  send('obCase:restricted',...Array(5).fill('Enter'),'write:Review a file','Enter');assert(!v().job);assert(state().restricted);
  slash('trust');send('y');assert(!state().restricted);
  send('obCase:broken','Enter');has('Unavailable');send('Enter');assert(!state().onboard.broken);
  send('obCase:storage','s');has('Session only');send('Escape','Enter','Enter','Enter','y');assert.equal(state().onboard.accounts[0].source,'Session only');
  send('obCase:agents');has('6 agents waiting');send('Enter','Enter','Enter','Enter','Enter');has('Try a prompt');
  send('firstRun','y','Enter');p=session(store);assert(p.state.provider);assert.equal(p.state.gate,'open');
  console.log('Onboarding, consent, account recovery, offline and restricted passed',minimal?'Minimal':'Pulse');
 }
}
{
 const {session,current,pfRead,pfRows}=new Function(src+';return {session,current,pfRead,pfRows}')();
 for(const minimal of [false,true]){
  const p=session(),s=p.state;s.min=minimal;
  const send=(...keys)=>keys.forEach(k=>{p.key(k);p.grid()}),r=()=>s.pf.r;
  send('restart','F9');assert.equal(s.overlay,'proof');send('F9','prefix','v','Enter');assert.equal(r().scenario,0);
  for(let i=0;i<15;i++){
   send('pfCase:'+i);assert.equal(r().scenario,i);
   for(let j=0;j<4;j++){send('End','Home','ArrowRight')}
   send('e','Enter','Enter','Escape','Escape','Escape');
   assert.equal(s.overlay,'proof');
   const obj=pfRead(r(),'full');assert(obj.simulation);assert.equal(obj.events.length,r().events.length);
   assert.equal(pfRead(r(),'detail',obj.cursor).events.length,0)
  }
  send('pfCase:1');for(let i=0;i<126;i++)p.advance();assert.equal(r().check,'Checks passed');
  send('pfCase:10','ArrowLeft','Enter');assert(!pfRows(s).some(x=>x.next==='!restore'));
  send('pfCase:11','ArrowLeft','ArrowDown','Enter','End','Enter');assert.equal(r().files.length,0);assert.equal(r().effects.length,2);assert.equal(r().check,'Stale');
  send('Home','Enter','End','Enter');assert.equal(r().files.length,1);
  send('F9','prefix','9','/','u','s','a','g','e','Enter');assert.equal(pfRows(s).length,1);
  send('Escape','F8','Escape');assert.equal(s.overlay,'proof');
  for(const cmd of ['audit','artifacts','verify','checkpoint mine','checkpoints','restore','evidence 1']){
   send('slashDemo','filter:'+cmd,'Enter');assert.equal(s.overlay,'proof',cmd)
  }
  send('F9','newSession',...'Run tests','Enter','F9');assert.equal(r().outcome,'Running');
  for(let i=0;i<130;i++)p.advance();assert.equal(r().check,'Checks passed');assert.equal(r().cents,8);
  console.log('F9 scenarios, live execution, navigation, recovery and exports passed',minimal?'Minimal':'Pulse')
 }
}
{
 const {session,pfRead}=new Function(src+';return {session,pfRead}')();
 const p=session();p.key('restart');p.key('pfCase:9');
 const record=pfRead(p.state.pf.r,'full');
 const run=(...args)=>require('node:child_process').spawnSync(process.execPath,[path.join(__dirname,'out/zrig.cjs'),'evidence',...args],{input:JSON.stringify(record),encoding:'utf8'});
 assert.equal(run('validate').status,0);
 assert.equal(JSON.parse(run('detail','0','Delegation','Tester').stdout).events.length,1);
 assert.equal(JSON.parse(run('detail','2').stdout).events[0].id,3);
 assert.equal(JSON.parse(run('summary').stdout).files,1);
 assert(!JSON.parse(run('status').stdout).events);
 record.events[0].id=44;assert.equal(run('validate').status,1);
 console.log('Evidence JSON queries, cursors and reference checks passed')
}
{
 const {session,current,exRows,exActive,exNames,pfRead,exCommands,rtCommands,exFlag}=new Function(src+';return {session,current,exRows,exActive,exNames,pfRead,exCommands,rtCommands,exFlag}')();
 assert(!Object.keys(exCommands).some(k=>Object.hasOwn(rtCommands,k)));
 for(const minimal of [false,true]){
  const p=session(),s=p.state,v=()=>current(s),x=()=>v().ex,r=()=>x().record;
  const send=(...keys)=>keys.forEach(k=>{p.key(k);const grid=p.grid();assert(grid.every(row=>row.length===76))});
  const pick=label=>{const i=exRows(s).findIndex(row=>row.label.startsWith(label));assert(i>=0,label);send('exRow:'+i)};
  const tick=n=>{while(n-->0)p.advance()};
  const slash=cmd=>send('slashDemo','filter:'+cmd,'Enter');
  send('restart');s.min=minimal;send('prefix','0');assert.equal(s.overlay,'execution');
  for(let i=0;i<27;i++){
   send('exCase:'+i);assert.equal(v().title,exNames[i]);
   for(const k of ['F4','F5','F6','F7','F9','F10']){send(k);assert(s.overlay,k)}
   for(let j=0;j<5;j++)send('ArrowRight','End','Home');
   for(let n=0;n<16;n++){
    assert(r().cents>=0&&r().cents+x().reserve<=x().cap);
    assert.equal(x().pool.snapshot().spent,r().cents);assert.equal(x().pool.snapshot().reserved,x().reserve);
    if(x().request){
     const used=r().cents;tick(30);assert.equal(r().cents,used);
     send('i');pick('Approve once');if(s.control.page==='Change budget')pick('Apply new ceiling')
    }else if(exActive(x()))send(' ');else break
   }
   assert.equal(x().phase,i===24?'Stopped':'Completed',exNames[i]);
   if(i!==24)assert.equal(r().check,'Acceptance verified');
   assert.equal(pfRead(r(),'full').execution.profile,x().profile);
   if(i===22)assert.equal(r().events.filter(e=>e.type==='Provider').length,2);
   if(i===23)assert.equal(r().effects.length,1)
  }
  send('exCase:0','a','F10');tick(12);assert.equal(r().cents,48);send('F10','p');tick(50);assert.equal(r().cents,48);send('p','a','F9');tick(60);assert.equal(r().check,'Acceptance verified');
  send('exCase:15','F10','Tab');pick('Decline');const n=r().cents;tick(99);assert.equal(r().cents,n);assert.equal(x().phase,'Partial');
  send('exCase:0');slash('budget 2.50');pick('Apply new ceiling');assert.equal(x().cap,250);
  slash('autonomy supervised');pick('Apply to this session');send(' ');assert.equal(x().phase,'Blocked');
  for(const cmd of Object.keys(exCommands)){slash(cmd);assert.equal(s.overlay,'execution',cmd)}
  send('newSession',...'Run tests','Enter','F10','p');const j=v().job;tick(10);assert.equal(j.clock,0);send('p','F10');tick(130);assert.equal(j.state,'done');
  console.log('F10 · 27 scenarios, live jobs, intervention, limits, clocks and commands passed',minimal?'Minimal':'Pulse')
 }
 assert.equal(exFlag('--budget','-1'),false);assert.equal(exFlag('--deadline','2h'),'execution.minutes=120')
}
{
 const {allocationOwner}=new Function(src+';return {allocationOwner}')();
 const budget=allocationOwner(5000),agents=Array.from({length:100},(_,i)=>'agent-'+i);
 for(const id of agents){
  assert(budget.reserve(id,50));assert(budget.reserve(id,50));assert(!budget.reserve(id,51))
 }
 assert(!budget.reserve('extra',1));
 budget.connected(false);
 for(const id of agents){
  assert(!budget.settle(id,51));assert(budget.settle(id,37));assert(budget.settle(id,37));assert(!budget.settle(id,38))
 }
 assert(!budget.reserve('more',1));
 assert.deepEqual(budget.snapshot(),{ceiling:5000,available:1300,spent:3700,reserved:0,online:false});
 budget.connected(true);assert(budget.reserve('more',1300));assert(!budget.reserve('extra',1));
 console.log('100 simulated agents · reservation, retry, settlement and disconnection passed')
}
{
 const {session,current,exRows,lcKey,lcState,lcRead}=new Function(src+';return {session,current,exRows,lcKey,lcState,lcRead}')();
 for(const minimal of [false,true]){
 const disk=new Map(),store={getItem:k=>disk.get(k),setItem:(k,d)=>disk.set(k,d)};let p;
 const fresh=()=>{p=session(store);p.key('restart');p.state.min=minimal};
 const v=()=>current(p.state),x=()=>v().ex,send=(...keys)=>keys.forEach(k=>{p.key(k);p.grid()}),slash=t=>send('slashDemo','filter:'+t,'Enter'),row=t=>{const i=exRows(p.state).findIndex(x=>x.label.startsWith(t));assert(i>=0,t+' in '+JSON.stringify(exRows(p.state).map(x=>x.label)));send('exRow:'+i)},tick=n=>{while(n-->0)p.advance()};
 fresh();send('exCase:23','l');row('Restart execution');row('Restart from');assert.equal(x().phase,'Paused');
 const prior=x().record.cents;fresh();slash('recover');row('Recover from');assert.equal(x().record.cents,prior);assert.equal(v().life.seen,1);
 send('p',' ');assert.equal(x().record.effects.length,1);send('a');tick(100);assert.equal(x().phase,'Completed');
 assert.equal(x().pool.snapshot().spent,x().record.cents);
 send('newSession',...'Run tests','Enter');tick(40);const id=v().life.id;assert.equal(lcRead(p.state,v()).id,id);
 fresh();send('lcRecover');row('Recover from');assert.equal(v().life.id,id);assert.equal(x().phase,'Paused');send('p','F10');tick(145);assert.equal(x().phase,'Completed');
 send('F6','m');assert.equal(p.state.control.page,'Call meter');assert(v().life.calls.length>0);
 send('F10','newSession',...'Fix CSV','Enter');tick(30);assert.equal(p.state.waiting,'approve');
 fresh();send('lcRecover');row('Recover from');assert.equal(p.state.waiting,'approve');assert(!v().grant);send('p','F10');tick(25);assert.equal(v().job.clock,24);
 const key=lcKey(p.state,v()),obj=JSON.parse(disk.get(key));obj.schema=1;disk.set(key,JSON.stringify(obj));assert(lcRead(p.state,v()).migrated);
 obj.schema=99;disk.set(key,JSON.stringify(obj));assert.throws(()=>lcRead(p.state,v()),/Unsupported/);
 console.log('Standalone restart, evidence, pending approvals and migration passed',minimal?'Minimal':'Pulse')
 }
}
{
 const {apStyle,apText,apRatio,apSet,apOptions,adjacent,readPrefs,apGet}=new Function(src+';return {apStyle,apText,apRatio,apSet,apOptions,adjacent,readPrefs,apGet}')();
 const p=session({light:true,reduce:true}),s=p.state,send=(...keys)=>keys.forEach(p.key);
 const command=q=>send('slashDemo','filter:'+q,'Enter');
 const set=(id,v)=>apSet(s,apOptions.find(o=>o.id===id),v);
 send('restart');assert(apStyle(s).light&&!apStyle(s).animate);
 send('prefix','q','ArrowRight','ArrowRight');assert(!apStyle(s).light);send('Escape');assert(apStyle(s).light);
 send('continueDemo','approvalDemo','Tab',' ','ArrowLeft');
 const draft=current(s).draft,pick=s.pick;
 send('prefix','q','ArrowRight','ArrowRight','Enter');
 assert.equal(current(s).draft,draft);assert.equal(s.pick,pick);assert.equal(s.overlay,'approve');assert(!apStyle(s).light);
 send('restart');assert(!apStyle(s).light);
 command('theme light');assert(apStyle(s).light);
 command('linear on');assert(apStyle(s).linear);send('approvalDemo','Tab','Enter');
 assert.equal(s.pick,-1);assert.match(apText(s,p.grid()),/No selection/);
 send('3');assert.equal(s.pick,-1);send('2');assert.equal(s.overlay,'approve');send('Enter');assert.equal(s.overlay,'');
 set('linear','Off');set('period','F6');set('comma','F6');assert.match(s.notice,/already assigned/);
 send('prefix','.');assert.equal(s.overlay,'usage');send('Escape');
 assert.equal(readPrefs('appearance.theme = "dark"','project').entries.length,0);
 let pairs=0;
 for(const theme of ['Dark','Light'])for(const contrast of ['High','Standard'])for(const style of ['Pulse','Minimal']){
  set('theme',theme);set('contrast',contrast);s.min=style==='Minimal';
  for(const k of ['restart','continueDemo','F1','F2','F3','F4','F5','F6','F7','F8','F9','F10','appearanceDemo','Escape','approvalDemo','Tab','exCase:18','v','exCase:8','i','pfCase:9']){
   send(k);
   const grid=p.grid(),colors=s.apPaint.colors,checked=new Set();
   for(const [ch,c,h] of grid.flat()){
    if(!ch.trim()||checked.has(c+'-'+h))continue;
    checked.add(c+'-'+h);pairs++;
    assert(apRatio(colors[c],colors[h])>=(contrast==='High'?7:4.5),[theme,contrast,k,ch,colors[c],colors[h]].join(' '))
   }
  }
 }
 send('restart');set('glyphs','ASCII');assert(p.grid().flat().every(c=>/^[ -~]*$/.test(c[0])));
 set('reset','Reset');assert.equal(apGet(s,'theme'),'Auto');
 for(const glyph of ['e\u0301','👩‍💻','界','🇬🇧']){
  const v={draft:'a'+glyph,cursor:1};v.cursor=adjacent(v,1);assert.equal(v.cursor,v.draft.length);assert.equal(adjacent(v,-1),1)
 }
 send('restart','write:界👩‍💻e\u0301','Backspace');assert.equal(current(s).draft,'界👩‍💻');
 assert(p.grid().flat().some(c=>c[0]==='界'&&c[5]===2));
 console.log('Appearance, previews, scopes, approvals, graphemes and '+pairs+' rendered contrast checks passed')
}
for(const min of [false,true]){
 const p=session(),v=()=>current(p.state),send=(...keys)=>keys.forEach(k=>{p.key(k);p.grid()});
 send("restart","newSession","write:Review CSV tests","Enter");for(let i=0;i<150;i++)p.advance();p.state.min=min;
 const slash=q=>send('slashDemo','filter:'+q,'Enter');
 slash('task');const id=v().cx.id;assert(v().cx.tasks[0].prior);
 slash('undotask');assert.notEqual(v().cx.id,id);
 send('exCase:0','Escape','Escape','Escape');assert.equal(v().ex.phase,'Running');
 slash('stop');send('Escape','Escape');assert.equal(v().ex.phase,'Running');
 send('reset','example','approvalDemo','Escape','Escape');assert(p.state.waiting);
 slash('review');assert.equal(p.state.overlay,'approve');send('Escape');assert(p.state.waiting);
 console.log('Undo task, pending approval and non-destructive Escape passed',min?'Minimal':'Pulse')
}
