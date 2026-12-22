// Original 15-bar score. All instruments are calculated locally.
import {writeFileSync} from 'node:fs';
const hz=48000, len=30*hz, tau=2*Math.PI;
const L=new Float32Array(len), R=new Float32Array(len);
let seed=93;
function noise(){seed=(Math.imul(seed,1664525)+1013904223)>>>0;return seed/2147483648-1;}
function event(start,dur,gain,pan,signal){
  const offset=Math.round(start*hz);
  for(let i=0;i<dur*hz && offset+i<len;i++){
    const t=i/hz, s=signal(t,t/dur)*gain*Math.min(1,(dur-t)*50);
    L[offset+i]+=s*Math.sqrt(1-pan); R[offset+i]+=s*Math.sqrt(1+pan);
  }
}
const sin=Math.sin, exp=Math.exp;
function note(start,midi,gain,dur,pan=0,soft=false){
  const w=tau*440*2**((midi-69)/12);
  event(start,dur,gain,pan,(t,u)=>{
    const a=Math.min(1,t/(soft?.18:.006))*exp(-(soft?2.2:5)*u);
    return a*(sin(t*w+.7*exp(-16*t)*sin(2*w*t))+.18*sin(2.001*w*t)+.11*sin(3*w*t));
  });
}
const bars=[[38,57,61,64,68],[35,54,57,61,64],[31,50,54,57,61],[33,52,57,59,64]];
for(let b=0;b<15;b++){
  const at=2*b,chord=bars[[0,1,2,3,0,1,2,3,1,2,3,1,2,0,0][b]], pause=b===7;
  for(let j=1;j<5;j++)note(at,chord[j],pause?.017:.044,2.9,(j%2?1:-1)*.44,true);
  if(pause) continue;
  note(at,chord[0],.2,1.9);
  if(b===14)continue;
  for(const [i,p] of [2,4,3,2,1,3,4,2].entries()){
    if((i+b)%3===0||b>12)continue;
    const t=at+i*.25, pan=.4*sin(3.2*b+i);
    note(t,chord[p]+12,.079,.92,pan);note(t+.375,chord[p]+12,.025,.81,-pan);
  }
  for(const beat of [0,1,1.75]){
    if(beat>1&&b%2===0)continue;
    event(at+beat,.34,.29,0,t=>sin(tau*(51*t+2.1*(1-exp(-34*t))))*exp(-14*t));
  }
  for(const beat of [.5,1.5]){
    event(at+beat,.13,.08,-.14,t=>(noise()+sin(1130*t))*exp(-34*t));
    event(at+beat+.25,.05,.035,.4,t=>noise()*exp(-85*t));
  }
}
for(const t of [3,8,12.5,19.5,23,26.5]){
  let low=0;
  event(t-.44,.68,.072,.12,(s,u)=>{low+=.12*(noise()-low);return low*exp(-38*(u-.63)**2);});
  note(t,74,.12,.67,.2);
}
for(const t of [.31,1.05,3.5,3.75,4,5.9,9,13.7,20.2,20.72,22.12,27.1]){
  event(t,.045,.14,-.1,s=>(noise()+sin(6600*s))*exp(-105*s));
}
for(const [t,p] of [[14,57],[14.17,54],[22.5,73],[22.67,78],[23,81],[26.5,78],[26.75,81],[27,85],[27,90]]){
  note(t,p,.115,1.5);note(t+.25,p,.032,1.15,-.4);
}
const buf=Buffer.alloc(44+4*len);
buf.write('RIFF');buf.writeUInt32LE(buf.length-8,4);buf.write('WAVEfmt ',8);
buf.writeUInt32LE(16,16);buf.writeUInt16LE(1,20);buf.writeUInt16LE(2,22);
buf.writeUInt32LE(hz,24);buf.writeUInt32LE(4*hz,28);buf.writeUInt16LE(4,32);buf.writeUInt16LE(16,34);
buf.write('data',36);buf.writeUInt32LE(4*len,40);
for(let i=0;i<len;i++){
  const gain=29500*Math.min(1,i/500,(len-i)/(hz*1.6));
  buf.writeInt16LE(Math.tanh(L[i]*1.55)*gain,44+4*i);buf.writeInt16LE(Math.tanh(R[i]*1.55)*gain,46+4*i);
}
writeFileSync('assets/score.wav',buf);
