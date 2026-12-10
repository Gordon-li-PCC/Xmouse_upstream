(() => {
  'use strict';
  const stage = document.getElementById('stage');
  const viewport = document.getElementById('viewport');
  const byId = new Map(steps.map((s,i) => [s.id,i]));
  let current = 0;
  let closed = false;
  let toastTimer;
  let frameToken = 0;
  const escape = value => String(value ?? '').replace(/[&<>"']/g,c=>({'&':'&amp;','<':'&lt;','>':'&gt;','"':'&quot;',"'":'&#39;'}[c]));
  const rectStyle = ([x,y,w,h]) => 'left:'+x+'px;top:'+y+'px;width:'+w+'px;height:'+h+'px';
  const screen = (image,blurred=false) => '<img class="screen'+(blurred?' blurred':'')+'" alt="'+escape({login:'微软账户登录界面',code:'登录验证码示例',home:'软件首页',settings:'设置界面',walk:'步行图层键鼠绑定',vehicle:'载具图层键鼠绑定',test:'手柄模拟测试界面'}[image])+'" src="'+ASSETS[image]+'" draggable="false">';
  const ring = (rect,clickable=false) => '<div class="focus-ring'+(clickable?' clickable':'')+'" style="'+rectStyle([Math.max(0,rect[0]-5),Math.max(0,rect[1]-5),rect[2]+10,rect[3]+10])+'"></div>';
  const hotspot = (rect,action,label) => '<button class="hotspot" data-action="'+action+'" aria-label="'+escape(label)+'" style="'+rectStyle(rect)+'"></button>';
  const back = () => '<button class="quiet" data-action="back">← 上一步</button>';
  const sharp = (image,rect) => {
    const [x,y,w,h] = rect;
    const pad=5, l=Math.max(0,x-pad),t=Math.max(0,y-pad),r=Math.min(1280,x+w+pad),b=Math.min(820,y+h+pad);
    return '<img class="clear-screen" alt="" src="'+ASSETS[image]+'" style="--clip:inset('+t+'px '+(1280-r)+'px '+(820-b)+'px '+l+'px round 10px)">';
  };
  function resize() {
    const padding=innerWidth<700?16:48;
    const chromeHeight=innerWidth<700?50:58;
    const scale=Math.min((innerWidth-padding-2)/1280,(innerHeight-padding-chromeHeight-5)/820,1.35);
    const value=Math.max(.12,scale);
    viewport.style.width=1280*value+'px';
    viewport.style.height=820*value+'px';
    stage.style.transform='scale('+value+')';
  }
  function go(target,focus=true) {
    const index=typeof target==='number'?target:byId.get(target);
    if(!Number.isInteger(index)||index<0||index>=steps.length)return;
    closed=false;
    document.querySelector('.window').hidden=false;
    document.getElementById('closed-notice')?.remove();
    current=index;
    render(focus);
    try {history.replaceState(null,'','#'+steps[current].id);} catch {}
    window.dispatchEvent(new CustomEvent('xflow:tutorial-step',{detail:getState()}));
    if(steps[current].id==='finish') window.dispatchEvent(new CustomEvent('xflow:tutorial-complete'));
  }
  function next(){if(current<byId.get('finish'))go(current+1);}
  function previous(){if(current>0)go(current-1);}
  function getState(){const s=steps[current];return {id:s.id,index:current,pptPage:s.ppt,chapter:s.chapter,closed};}
  function closeTutorial(){
    if(closed)return;
    closed=true;
    pressed.clear();
    document.querySelector('.window').hidden=true;
    const notice=document.createElement('section');
    notice.id='closed-notice';
    notice.className='closed-state';
    notice.setAttribute('role','status');
    notice.innerHTML='<h1 tabindex="-1">教程已关闭</h1><p>可以关闭此标签页，回到软件继续使用。</p>';
    document.body.appendChild(notice);
    notice.querySelector('h1').focus({preventScroll:true});
    window.dispatchEvent(new CustomEvent('xflow:tutorial-close',{detail:getState()}));
    // Browser-created tutorial windows can close themselves. For a manually
    // opened tab, the closed notice remains if the browser prevents closing.
    if(window.top===window)window.close();
  }
  function fullCard(s) {
    if(s.compact)return '<section class="continue-strip" aria-labelledby="step-title"><h2 id="step-title">'+escape(s.title)+'</h2>'+back()+'<button class="primary" data-action="next">继续 →</button></section>';
    const pos=s.card||[880,510,355];
    return '<section class="full-card" aria-labelledby="step-title" style="left:'+pos[0]+'px;top:'+pos[1]+'px;width:'+pos[2]+'px"><div class="eyebrow">'+escape(s.chapter)+'</div><h2 id="step-title">'+escape(s.title)+'</h2><p>'+escape(s.text)+'</p><div class="buttons"><button class="primary" data-action="next">'+escape(s.button||'继续')+'</button>'+back()+'</div></section>';
  }
  function positionTip(s,token) {
    if(token!==frameToken)return;
    const tip=stage.querySelector('.tip');
    if(!tip)return;
    if(s.tipWidth)tip.style.width=s.tipWidth+'px';
    const [x,y,w,h]=s.rect,tw=tip.offsetWidth,th=tip.offsetHeight,gap=27;
    let side=s.side||'right',tx,ty;
    const positions={
      right:[x+w+gap,y+h/2-th/2],
      left:[x-gap-tw,y+h/2-th/2],
      bottom:[x+w/2-tw/2,y+h+gap],
      top:[x+w/2-tw/2,y-gap-th]
    };
    const preference=[side,...['right','left','bottom','top'].filter(p=>p!==side)];
    for(const candidate of preference){
      const [cx,cy]=positions[candidate];
      if(cx>=20&&cx+tw<=1260&&cy>=20&&cy+th<=800){side=candidate;break;}
    }
    [tx,ty]=positions[side];
    tx=Math.max(20,Math.min(1260-tw,tx));
    ty=Math.max(20,Math.min(800-th,ty));
    tip.style.left=tx+'px';tip.style.top=ty+'px';tip.dataset.side=side;
    const arrow=side==='right'||side==='left'?y+h/2-ty-7:x+w/2-tx-7;
    tip.style.setProperty('--arrow',Math.max(24,Math.min((side==='right'||side==='left'?th:tw)-35,arrow))+'px');
  }
  function render(focus) {
    const s=steps[current],token=++frameToken;
    clearTimeout(toastTimer);
    document.getElementById('chapter').textContent=s.chapter;
    document.getElementById('progress').style.width=(current>=byId.get('finish')?100:current/(byId.get('finish'))*100)+'%';
    stage.dataset.step=s.id;
    stage.onclick=null;
    let html='';
    if(s.type==='cover') {
      html='<section class="cover"><div class="cover-copy"><div class="kicker">XSTREAM PAD / VEYRA</div><h1>X流柄‑Veyra<br><span>中文互动使用教程</span></h1><p>跟着原图，点击界面按钮学习<br>从登录开始，认识你的键鼠串流工具。</p><div class="cover-actions"><button class="primary" data-action="start">开始教程 <span aria-hidden="true">→</span></button><button class="outline" data-action="skip">直接预览首页</button></div><div class="cover-steps"><span>01 登录</span><b>—</b><span>02 首页</span><b>—</b><span>03 设置</span><b>—</b><span>04 键鼠 / F8</span></div></div><div class="cover-art"><img src="'+ASSETS.logo+'" alt="XStream Pad 霓虹主题 Logo，透明背景"><div class="edition">中文互动教程 · WEB 样例</div></div></section>';
    } else if(s.type==='intro'){
      html=screen(s.image,true)+'<div class="intro-layer" role="button" tabindex="0" data-action="next" aria-label="点击页面进入下一步"><div class="intro-content"><div class="kicker">开始之前 / BEFORE YOU START</div><h1 id="step-title">'+escape(s.title)+'</h1><p>'+escape(s.text)+'</p><div class="click-cue"><span class="click-dot"></span>点击页面进入下一步 <span aria-hidden="true">→</span></div></div></div>';
    } else if(s.type==='spot'){
      html=screen(s.image,!s.clear);
      if(!s.clear) html+=sharp(s.image,s.rect)+(s.extra?sharp(s.image,s.extra):'');
      html+=ring(s.rect,true)+(s.extra?ring(s.extra):'');
      html+=hotspot(s.rect,s.action||'next',s.action==='login'?'点击网址并继续教程':s.targetOnly?'点击微软帐户登录':'查看下一项：'+s.title);
      html+='<section class="tip" aria-labelledby="step-title"><span class="tip-arrow" aria-hidden="true"></span><div class="eyebrow"><span>'+escape(s.group||s.chapter)+'</span><span>'+escape(s.count?String(s.count).padStart(2,'0')+' / '+String(s.total).padStart(2,'0'):'点击引导')+'</span></div><h2 id="step-title">'+escape(s.title)+'</h2><p>'+escape(s.text)+'</p>'+(s.note?'<div class="note">'+escape(s.note)+'</div>':'')+'<footer>'+back()+(s.targetOnly?'<span class="quiet" style="cursor:default">点击高亮区域 →</span>':'<button class="primary" data-action="next">继续 →</button>')+'</footer></section>';
    } else if(s.type==='full'){
      html=screen(s.image)+fullCard(s);
      if(s.id==='settings-complete') html+=hotspot([340,199,600,61],'next','点击按键绑定进入下一步');
      if(s.id==='home-complete')html+=hotspot([29,242,152,30],'next','点击设置进入设置导览');
    } else if(s.type==='key'){
      html=screen(s.image)+ring(s.rect,true)+hotspot(s.rect,'test','点击 F8 提示进入手柄测试')+'<section class="f8-prompt" style="top:580px" aria-labelledby="step-title"><h2 id="step-title">现在，按 <kbd>F8</kbd> 打开手柄测试</h2><p>先点击一下教程窗口，再按 F8。<br>也可以点击页面左上角的 F8 按钮继续。</p>'+back()+'</section>';
    } else if(s.type==='test'){
      html=screen(s.image)+'<section class="full-card test-note" aria-labelledby="step-title"><div class="eyebrow">05 / 手柄测试</div><h2 id="step-title">绑定的按键可以在这里测试</h2><p>在软件中，按下已绑定的键鼠按键，可以在手柄图上查看反馈。</p><p>这里可以按 <kbd>W</kbd> 或 <kbd>Space</kbd> 体验教程反馈。</p><p style="font-size:12px;color:#9b8e7c">本页为网页演示；实际映射请在软件中测试。</p><div class="buttons"><button class="primary" data-action="finish">完成教程</button></div></section>'+hotspot([532,662,220,53],'return-binding','返回绑定 F8');
    } else if(s.type==='finish'){
      html=screen('home',true)+'<div class="intro-layer" style="cursor:default"><div class="intro-content" style="pointer-events:auto"><div class="kicker">准备就绪 / READY TO PLAY</div><h1 id="step-title">从登录到按键测试，已完成</h1><p>现在可以回到软件，使用自己的账户和实际配置继续体验。</p><button class="primary" data-action="close">关闭教程</button><button class="outline" data-action="start" style="color:white;border-color:#ffffff55;margin-left:18px">再看一遍</button></div></div>';
    } else if(s.type==='preview'){
      html=screen('home')+'<section class="full-card" style="left:880px;top:510px;width:355px"><div class="eyebrow">软件首页 / 界面预览</div><h2 id="step-title">已跳过教程</h2><p>这里是教程中的软件首页预览。你可以随时重新开始，或从设置部分继续。</p><div class="buttons"><button class="primary" data-action="settings">查看设置</button><button class="quiet" data-action="start">重新开始</button></div></section>'+hotspot([29,242,152,30],'settings','查看设置介绍');
    }
    stage.innerHTML=html;
    stage.querySelectorAll('[data-action]').forEach(button=>button.addEventListener('click',()=>act(button.dataset.action)));
    if(s.type==='spot')positionTip(s,token);
    resize();
    if(focus){
      const heading=stage.querySelector('#step-title');
      if(heading){heading.tabIndex=-1;heading.focus({preventScroll:true});}
    }
  }
  function act(action){
    switch(action){
      case 'start':go('login-intro');break;
      case 'next':next();break;
      case 'back':previous();break;
      case 'skip':go('preview');break;
      case 'settings':go('settings-language');break;
      case 'finish':go('finish');break;
      case 'close':closeTutorial();break;
      case 'test':go('controller-test');break;
      case 'return-binding':go('f8-prompt');break;
      case 'login':
        // A guided demonstration: advance directly without authenticating a real account.
        go('home-status');
        break;
    }
  }
  const feedbackMap={KeyW:{label:'W → 左摇杆向前',pos:[474,272,48,30]},KeyA:{label:'A → 左摇杆向左',pos:[455,294,30,46]},KeyS:{label:'S → 左摇杆向后',pos:[474,333,48,30]},KeyD:{label:'D → 左摇杆向右',pos:[511,294,30,46]},Space:{label:'Space → A',pos:[772,336,40,40]},KeyR:{label:'R → X',pos:[727,296,40,40]},KeyE:{label:'E → B',pos:[809,296,40,40]}};
  const pressed=new Set();
  function updateFeedback(){
    stage.querySelectorAll('.key-feedback,.feedback-dot').forEach(e=>e.remove());
    if(steps[current].type!=='test')return;
    for(const code of pressed){
      const f=feedbackMap[code];if(!f)continue;
      const dot=document.createElement('div');dot.className='feedback-dot';dot.setAttribute('aria-hidden','true');dot.style.cssText='position:absolute;z-index:3;pointer-events:none;border:3px solid #f3452c;border-radius:50%;background:#f3452c55;box-shadow:0 0 15px #ff603b99;'+rectStyle(f.pos);stage.appendChild(dot);
    }
    const labels=[...pressed].map(c=>feedbackMap[c]?.label).filter(Boolean);
    if(labels.length){const el=document.createElement('div');el.className='key-feedback';el.textContent=labels.join(' · ');el.setAttribute('role','status');stage.appendChild(el);}
  }
  document.addEventListener('keydown',e=>{
    if(closed||e.repeat||e.ctrlKey||e.metaKey||e.altKey)return;
    const s=steps[current];
    if(e.key==='F8'){
      e.preventDefault();
      if(s.type==='test')go('f8-prompt');
      else if(['key','walk-full','walk-layer','vehicle-layer'].includes(s.type))go('controller-test');
      return;
    }
    if(s.type==='test'&&feedbackMap[e.code]){
      e.preventDefault();pressed.add(e.code);updateFeedback();return;
    }
    if(s.type==='intro'&&(e.key==='Enter'||e.code==='Space')){e.preventDefault();next();}
  });
  document.addEventListener('keyup',e=>{pressed.delete(e.code);updateFeedback();});
  window.addEventListener('blur',()=>{pressed.clear();updateFeedback();});
  window.addEventListener('resize',resize);
  document.getElementById('home').addEventListener('click',()=>go('cover'));
  document.getElementById('skip').addEventListener('click',()=>go('preview'));
  document.getElementById('skip').title='跳过教程，查看软件首页';
  document.getElementById('brand-logo').src=ASSETS.logo;
  window.XFlowTutorial=Object.freeze({start:()=>go('login-intro'),home:()=>go('cover'),skip:()=>go('preview'),close:closeTutorial,goTo:id=>go(id),getState});
  const initial=location.hash.slice(1);
  go(byId.has(initial)?initial:'cover',false);
})();
