$ErrorActionPreference='Stop'
Add-Type -AssemblyName System.Windows.Forms,System.Drawing
$p=Get-Process -Id ([int]$env:XSP_OWNER)
$menu=New-Object System.Windows.Forms.ContextMenuStrip
$open=$menu.Items.Add('打开 X流柄')
$exitItem=$menu.Items.Add('退出 X流柄')
$n=New-Object System.Windows.Forms.NotifyIcon
$n.Text='X流柄 · 后台运行'
$n.Icon=[Drawing.Icon]::ExtractAssociatedIcon($env:XSP_EXE)
$n.ContextMenuStrip=$menu
$script:quit=$false
$show={[Windows.Forms.Application]::ExitThread()}
$n.add_DoubleClick($show);$open.add_Click($show)
$exitItem.add_Click({$script:quit=$true;[Windows.Forms.Application]::ExitThread()})
$t=New-Object System.Windows.Forms.Timer
$t.Interval=500
$t.add_Tick({if($p.HasExited){[Windows.Forms.Application]::ExitThread()}})
try {
    $n.Visible=$true
    [Console]::Out.WriteLine('ready');[Console]::Out.Flush()
    $t.Start()
    [Windows.Forms.Application]::Run()
} finally { $t.Dispose();$n.Visible=$false;$n.Dispose();$menu.Dispose() }
if($script:quit){exit 23}
