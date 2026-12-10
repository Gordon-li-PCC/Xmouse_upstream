// Coordinates refer to the original 1280 × 820 screenshots.
// PPT page numbers follow the user's references, rather than ZIP filenames.
const homeTour = [
  {id:'home-status',rect:[12,790,326,30],title:'先看底部状态栏',text:'从左到右：登录状态、主机数量、当前游戏方案，以及键鼠输入频率。这里可以快速确认软件当前的运行状态。',side:'top'},
  {id:'home-account',rect:[24,95,212,62],title:'账户信息',text:'这里显示登录状态和玩家名称。登录后，可以使用账户下的 Xbox 主机。',side:'right'},
  {id:'home-host',rect:[24,161,213,75],title:'主机与连接状态',text:'查看当前主机的名称、待机状态，以及软件是否已经与主机连接。',side:'right'},
  {id:'home-settings',rect:[29,242,152,30],title:'设置入口',text:'账号卡片内的「设置」按钮可以进入按键绑定、灵敏度、画面与连接等设置。稍后我们会逐项介绍。',side:'right'},
  {id:'home-profile',rect:[28,280,202,40],title:'选择手柄方案',text:'这里切换当前游戏使用的配置文件。不同游戏可以使用不同的按键绑定与灵敏度。',side:'right'},
  {id:'home-direct',rect:[462,231,168,53],title:'串流直连',text:'这是当前选中的连接模式。选择后，电脑可以接收 Xbox 的串流画面。',side:'left'},
  {id:'home-lowlatency',rect:[638,231,168,53],title:'低延迟键鼠',text:'这里切换低延迟键鼠模式。请根据你实际使用的画面来源和连接方式选择模式。',side:'right'},
  {id:'home-veyra',rect:[462,298,356,53],title:'Veyra 联动',text:'这里进入 Veyra 联动模式，用于配合 Veyra 使用键鼠映射。',side:'right'},
  {id:'home-console',rect:[494,363,297,29],title:'选择 Xbox 主机',text:'从这里选择要连接的 Xbox。右侧同时显示主机的电源状态。',side:'right'},
  {id:'home-play',rect:[540,403,200,92],title:'Play：开始连接',text:'确认模式和主机后，点击 Play 开始连接。教程里会继续介绍界面，不会实际连接主机。',side:'right'},
  {id:'home-game',rect:[510,505,254,31],title:'当前游戏方案',text:'在这里选择游戏方案。请确认它与你准备游玩的游戏一致。',side:'right'},
  {id:'home-picture',rect:[515,543,222,30],title:'画面显示位置',text:'Picture 用来选择画面在这台电脑上显示，还是通过电视等方式查看。',side:'right'},
  {id:'home-capture',rect:[595,580,98,27],title:'采集卡模式',text:'使用采集卡查看画面时，在对应模式下使用这个选项。灰色状态表示当前条件下不可选择。',side:'right'},
  {id:'home-display-note',rect:[514,620,253,30],title:'画面打开方式',text:'这里说明当前模式会如何打开画面。图中选择的是在本机的独立窗口显示。',side:'right'},
  {id:'home-sensitivity',rect:[444,654,398,30],title:'灵敏度概览',text:'这里汇总当前全局、视角和瞄准灵敏度。需要调整时，可从设置进入灵敏度页面。',side:'top'},
  {id:'home-shortcuts',rect:[1054,84,206,79],title:'最后，检查快捷键',text:'右上角检查 Veyra 已保存的快捷键是否发生变化。「重新检查」可以再次核对。',side:'left'}
];
const settingsTour = [
  {id:'settings-language',rect:[1080,86,160,35],title:'界面语言',text:'从这里选择界面语言。当前截图使用 CN简体。',side:'left'},
  {id:'settings-bind',rect:[340,199,600,61],title:'按键绑定',text:'设置键盘按键、鼠标按键分别对应手柄的哪个动作。步行和载具可以使用不同图层。',side:'bottom'},
  {id:'settings-sensitivity',rect:[340,260,600,61],title:'灵敏度',text:'在这里调整视角、瞄准、死区等相关参数。',side:'bottom'},
  {id:'settings-hold',rect:[340,321,600,61],title:'按一次即可',text:'让指定按钮保持按下，再按一次解除，适合需要持续按住的动作。',side:'bottom'},
  {id:'settings-picture',rect:[340,425,600,61],title:'画面与连接',text:'选择电视模式、电脑模式和输入方式，按你的实际设备组合设置。',side:'top'},
  {id:'settings-console',rect:[340,486,600,61],title:'哪台主机？',text:'选择要游玩的 Xbox 主机。拥有多台主机时，先确认目标主机。',side:'top'},
  {id:'settings-xbox',rect:[340,547,600,60],title:'Xbox 设置',text:'查看主机远程功能与电源模式相关设置，连接前可以从这里核对。',side:'top'},
  {id:'settings-dependencies',rect:[340,607,600,60],title:'运行依赖管理',text:'检查虚拟手柄和运行组件，也可以在这里安装或移除组件。',side:'top'},
  {id:'settings-more',rect:[340,667,600,61],title:'更多设置',text:'这里管理后台运行和映射提示音等选项。',side:'top'},
  {id:'settings-sponsor',rect:[969,174,278,435],title:'自愿赞助',text:'右侧是软件原有的自愿赞助区域。是否赞助由你自行决定。',side:'left'},
  {id:'settings-repository',rect:[969,621,278,77],title:'项目仓库',text:'这里显示项目仓库与维护者信息，可用于了解项目和反馈问题。',side:'left'},
  {id:'settings-account',rect:[340,747,90,27],title:'账户相关设置',text:'页面更下方是账户区域；在实际软件里可以继续向下滚动查看。',side:'top'}
];
const steps = [
  {id:'cover',type:'cover',chapter:'',ppt:1},
  {id:'login-intro',type:'intro',image:'login',chapter:'01 / 登录',ppt:2,title:'使用你在Xbox上登录的微软账户',text:'开始前，按下面的清单检查主机远程功能、电源模式和家庭网络'},
  {id:'login-click',type:'spot',image:'login',chapter:'01 / 登录',ppt:2,rect:[490,172,300,53],title:'点击这里登录',text:'使用你在 Xbox 上登录的微软账户。\n点击高亮的登录按钮，进入下一步。',side:'right',clear:true,targetOnly:true},
  {id:'login-code',type:'spot',image:'code',chapter:'01 / 登录',ppt:3,rect:[360,199,560,61],extra:[376,271,528,101],tipWidth:310,title:'打开网址，输入代码',text:'点击 microsoft.com/link，在打开的网页输入软件当前显示的代码。\n如果无法跳转网站，请使用管理员重新打开软件，或者手动输入网址。',note:'截图代码仅为示例。此处点击后模拟登录完成，进入首页介绍。',side:'right',targetOnly:true,action:'login'},
  ...homeTour.map((s,i)=>({...s,type:'spot',image:'home',chapter:'02 / 软件首页',ppt:5,group:'首页导览',count:i+1,total:homeTour.length})),
  {id:'home-complete',type:'full',image:'home',chapter:'02 / 软件首页',ppt:5,title:'这就是完整的软件首页',text:'首页介绍完成。点击「继续」，接下来介绍设置。',button:'继续 · 介绍设置',card:[880,510,355]},
  ...settingsTour.map((s,i)=>({...s,type:'spot',image:'settings',chapter:'03 / 设置',ppt:10,group:'设置导览',count:i+1,total:settingsTour.length})),
  {id:'settings-complete',type:'full',image:'settings',chapter:'03 / 设置',ppt:10,title:'设置介绍完成',text:'模糊蒙版已移除。点击「下一步」，查看键鼠绑定。',button:'下一步',card:[30,370,278]},
  {id:'walk-full',type:'full',image:'walk',chapter:'04 / 键鼠与图层',ppt:11,title:'完整的键鼠绑定页 · 继续认识图层',compact:true},
  {id:'walk-layer',type:'spot',image:'walk',chapter:'04 / 键鼠与图层',ppt:11,rect:[28,116,58,38],title:'步行图层：操作步行',text:'当前选中「步行」。这一层用来操作步行时的动作，例如移动、跳跃和冲刺。\n点击「继续」，查看载具图层。',clear:true,side:'bottom'},
  {id:'vehicle-layer',type:'spot',image:'vehicle',chapter:'04 / 键鼠与图层',ppt:12,rect:[88,116,60,38],title:'载具图层：操作载具',text:'当前选中「载具」。这一层用来操作驾驶时的动作，按键绑定可以与步行图层不同。',clear:true,side:'bottom'},
  {id:'f8-prompt',type:'key',image:'vehicle',chapter:'04 / 键鼠与图层',ppt:12,rect:[105,74,34,30]},
  {id:'controller-test',type:'test',image:'test',chapter:'05 / 手柄测试',ppt:13},
  {id:'finish',type:'finish',image:'home',chapter:'教程完成',ppt:5},
  {id:'preview',type:'preview',image:'home',chapter:'软件首页预览',ppt:5}
];
