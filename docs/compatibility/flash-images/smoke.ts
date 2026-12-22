import { renderFlashPoster, resetFlashPosters } from '../../../src/services/flashPosterRenderer';
document.getElementById('run')!.onclick = async () => {
 const result = document.getElementById('result')!;
 try {
  result.textContent = 'Capturing…';
  document.getElementById('images')!.replaceChildren();
  document.getElementById('live')!.replaceChildren(document.createTextNode('Independent live player:'));
  resetFlashPosters();
  const data = new Uint8Array(await (await fetch(new URL('./poster-frames.swf', import.meta.url))).arrayBuffer());
  const runtime = (window as any).dirplayer_RufflePlayer.newest();
  const live = runtime.createPlayer(); live.style.width='120px';live.style.height='120px';
  document.getElementById('live')!.appendChild(live);
  await live.ruffle().load({data,autoplay:'on',volume:0,preferredRenderer:'canvas',splashScreen:false});
  await new Promise(r=>setTimeout(r,120)); live.GotoFrame(3,true);
  const lines = [];
  for (const frame of [1,2,3,1]) {
   const pixels = await renderFlashPoster(data,20,20,frame,async()=>runtime,document.baseURI);
   const center = Array.from(pixels.slice((10*20+10)*4,(10*20+10)*4+4));
   const expected = [[255,0,0,255],[0,255,0,255],[0,0,255,255]][frame-1];
   if (JSON.stringify(center)!==JSON.stringify(expected)) throw new Error(`Frame ${frame}: ${center}`);
   const canvas = document.createElement('canvas'); canvas.width=20;canvas.height=20;
   canvas.getContext('2d')!.putImageData(new ImageData(new Uint8ClampedArray(pixels),20,20),0,0);
   document.getElementById('images')!.appendChild(canvas); lines.push(`Frame ${frame}: [${center}]`);
  }
  const liveFrame=Number(live.GetVariable('_root._currentframe'));
  if(liveFrame!==3)throw new Error(`Live frame changed: ${liveFrame}`);
  lines.push('Independent live timeline: frame 3 unchanged');lines.push('PASS — real Ruffle canvas pixels match all frames');
  result.textContent=lines.join('\n');
 } catch(error) {result.textContent='FAIL: '+String(error);}
};