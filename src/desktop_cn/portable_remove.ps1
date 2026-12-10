$ErrorActionPreference='Stop'
Add-Type -AssemblyName System.Windows.Forms
try {
    $dir=(Resolve-Path -LiteralPath $env:XSP_TEST_DIR).Path
    if((Get-Content -LiteralPath (Join-Path $dir 'xsp-dev-runtime.flag') -Raw).Trim() -ne 'xstreampad-veyra-cn-test'){throw '不是此开发测试版的运行目录。'}
    $expected=[IO.Path]::GetFullPath((Join-Path $dir 'XStreamPad.exe'))
    $p=Get-Process -Id ([int]$env:XSP_OWNER) -ErrorAction SilentlyContinue
    if($p -and !$p.WaitForExit(15000)){throw '请先退出测试程序。'}
    if(@(Get-Process -Name XStreamPad -ErrorAction SilentlyContinue | Where-Object Path -eq $expected).Count){throw '此测试版仍在运行，请从托盘退出后再试。'}
    foreach($name in 'XStreamPad.exe','ViGEmClient.dll','ViGEmClient-LICENSE.txt','portable.flag','xsp-dev-runtime.flag','教程测试.cmd','卸载测试程序.cmd'){
        $f=Join-Path $dir $name
        if(Test-Path -LiteralPath $f -PathType Leaf){Remove-Item -LiteralPath $f}
    }
    [void][Windows.Forms.MessageBox]::Show('测试程序已移除。个人配置、键位、鼠标布局和源码均保留。','X流柄')
}catch{[void][Windows.Forms.MessageBox]::Show($_.Exception.Message,'未完成卸载')}
