// Rebuild the workshop sunrise and star frames with @napi-rs/canvas.
const fs=require('node:fs'),path=require('node:path'),{createCanvas}=require('@napi-rs/canvas');
const art=createCanvas(1,1),el=()=>art;art.clientWidth=928;art.clientHeight=146;
function draw(t){
 const c=el('canvas'), w=c.clientWidth, h=c.clientHeight;if(!w||!h)return;
 const W=c.width=Math.max(105,Math.round(w*56/h)),H=c.height=56,g=c.getContext('2d');
 function rect(x,y,a,b,col){g.fillStyle=col;g.fillRect(Math.floor(x),Math.floor(y),a,b)}
 const word=['00000000000001100000000','00000000000000000000000','11111001101101100111110','00011001110001101100110','00110001100001101100110','01100001100001100111110','11111001100001100000110','00000000000000000111100'];
 const s=W<265?2:3, left=W<265?3:7, span=W-left-23*s;
 const colors=['#03715f','#06766c','#007578','#016785','#115c9a','#4457a4','#65459e','#733e96'];
 word.forEach((r,y)=>[...r].forEach((v,x)=>{if(v==='1')rect(left+x*s,Math.round((H-8*s)/2)+y*s,s,s,y===0?'#c26325':colors[y])}));
 const start=W-span+4,L=W-start,sun=start+Math.floor(L*.64);
 let seed=1823;const rnd=()=>{seed=seed*16807%2147483647;return seed/2147483647};
 for(let y=0;y<56;y++){const grad=g.createLinearGradient(start,0,W,0);grad.addColorStop(0,'#f6f7fa');grad.addColorStop(.61,'rgb('+[Math.floor(209+46*Math.min(1,y/26)),Math.floor(225-y*.86),Math.floor(254-y*1.94)].join(',')+')');grad.addColorStop(1,'#e7e8f6');g.fillStyle=grad;g.fillRect(start,y,L,1)}
 for(let j=0;j<L*.21;j++){let x=start+rnd()*L,y=rnd()*34,star=rnd();g.globalAlpha=.55+.35*Math.sin(j*11+t/950);rect(x,y,1,1,'#9291c7');if(star>.94){rect(x-1,y,3,1,'#ba6b38');rect(x,y-1,1,3,'#ba6b38')}}g.globalAlpha=1;
 let r=W<265?10:13;
 for(let y=-r;y<=r;y++){if(y===1||y===5||y===8||y===10)continue;let a=Math.round(Math.sqrt(r*r-y*y));rect(sun-a,25+y,a*2+1,1,y<-6?'#ffcf6b':y<0?'#ffb25c':y<6?'#f88a61':'#eb6673')}
 g.globalAlpha=1;
 function ridge(pts,col,light,edge){
 let a=0,d=0;for(let i=0;i<L;i++){
 let x=i/L;while(x>pts[a+1][0])a++;
 let [x1,y1]=pts[a],[x2,y2]=pts[a+1],k=(x-x1)/(x2-x1);d=d*.68+(rnd()-.5)*1.5;
 let y=Math.round(y1+(y2-y1)*k+d);rect(start+i,y,1,56-y,col);
 if(y2>y1&&light){let hh=Math.ceil((1-k)*6+rnd()*1.7);rect(start+i,y,1,hh,light);if(edge&&y<28)rect(start+i,y,1,Math.max(1,Math.floor(hh*.5)),edge)}
 }}
 ridge([[0,56],[.09,43],[.17,38],[.22,40],[.34,25],[.42,32],[.47,28],[.57,38],[.69,35],[.77,28],[.83,36],[.94,19],[1,30]],'#b8add9','#e8bfd2','#ffe1cf');
 ridge([[0,56],[.14,47],[.25,35],[.29,38],[.39,25],[.43,26],[.48,19],[.54,30],[.57,29],[.68,43],[.76,39],[.88,25],[.93,30],[1,17]],'#817ab6','#aa98cf','#f2c1ba');
 ridge([[0,56],[.15,49],[.24,44],[.28,45],[.37,37],[.47,42],[.54,38],[.64,46],[.79,40],[.93,29],[1,32]],'#526494','#747fb4');
 for(let i=0;i<L;i++){let x=i/L;let y=Math.round(56-6*Math.sin(x*4)-18*x*x*x*x-3*Math.sin(x*9));rect(start+i,y,1,60-y,'#273f66');if(rnd()<.24){let ht=1+Math.floor(rnd()*(5+Math.abs(.56-x)*16));for(let k=0;k<ht;k++){let a=Math.floor(k*.24);rect(start+i-a,y-ht+k,2*a+1,1,'#273f66')}}}
 for(let i=0;i<4;i++){let n=start+L*(.6+.047*i),y=50-2*Math.sin(i);rect(n,y,1,1,i%2?'#ffe3a9':'#fbad8b')}
}

draw(0);const b=createCanvas(864,144),g=b.getContext('2d');
g.fillStyle='#f6f7fa';g.fillRect(0,0,864,144);g.imageSmoothingEnabled=false;g.drawImage(art,0,4,864,136);
fs.writeFileSync(path.join(__dirname,'sunrise.png'),b.toBuffer('image/png'));
for(let i=0;i<16;i++){
 const tile=createCanvas(240,48),p=tile.getContext('2d');
 for(let j=7;j>=0;j--){p.globalAlpha=(1-j/8)*Math.min(1,(16-i)/4);p.fillStyle=j?'#7751a9':'#9c4823';p.fillRect(36+i*12-j*5,4+i*2-j,5,3)}
 fs.writeFileSync(path.join(__dirname,'dawn-'+String(i).padStart(2,'0')+'.png'),tile.toBuffer('image/png'))
}