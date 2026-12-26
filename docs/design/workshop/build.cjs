// One application, two adapters. Both outputs are self-contained and work offline.
const fs=require('node:fs'),path=require('node:path');
const read=name=>fs.readFileSync(path.join(__dirname,'src',name),'utf8');
const assets=path.join(__dirname,'assets');
const b64=name=>fs.readFileSync(path.join(assets,name)).toString('base64');
const tiles=fs.readdirSync(assets).filter(n=>/^star-\d+\.png$/.test(n)).sort().map(b64);
const art=source=>source.replace('__SUNRISE__',b64('sunrise.png')).replace('__DAWN__',JSON.stringify(fs.readdirSync(assets).filter(n=>n.startsWith('dawn-')).sort().map(b64))).replace('__MOUNTAIN__',b64('ridge.png')).replace('__TILES__',JSON.stringify(tiles));
const out=path.join(__dirname,'out');
fs.mkdirSync(out,{recursive:true});
const core=read('core.js')+'\n'+read('composer.js')+'\n'+read('files.js')+'\n'+read('permissions.js')+'\n'+read('extensions.js')+'\n'+read('knowledge.js')+'\n'+read('context.js')+'\n'+read('routing.js')+'\n'+read('onboarding.js')+'\n'+read('ledger.js')+'\n'+read('proof.js')+'\n'+read('allocation.js')+'\n'+'const lcBench='+fs.readFileSync(path.join(__dirname,'bench/results/summary.json'),'utf8')+';\n'+read('lifecycle.js')+'\n'+read('execution.js')+'\n'+read('control.js')+'\n'+read('appearance.js')+'\n'+read('contracts.js')+'\n'+read('config.js')+'\n'+read('settings.js');
const terminal=core+'\n'+art(read('terminal.js'));
const browser=read('routes.js')+'\n'+core+'\n'+art(read('browser.js'))+'\n'+read('mobile.js');
const shell=read('shell.html').replace('/*MOBILE*/',()=>read('mobile.css')).replace('<!--MOBILE-->',()=>read('mobile.html')).replace(/__FONT_(\w+)__/g,(_,name)=>b64(name+'.ttf'));
fs.writeFileSync(path.join(out,'zrig.cjs'),terminal);
fs.writeFileSync(path.join(out,'zrig.html'),shell.replace('/*APP*/',()=>browser));
