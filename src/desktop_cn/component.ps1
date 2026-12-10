$ErrorActionPreference='Stop'
[Console]::OutputEncoding=New-Object Text.UTF8Encoding($false)
$file=$env:XSP_INSTALLER
function Verify([string]$path) {
    if ((Get-FileHash -LiteralPath $path -Algorithm SHA256).Hash -ne '89220A7865076B342892F98865F3499FB7C4CFD673159E89D352C360FD014C6A'){throw '驱动安装程序哈希不匹配，操作已取消。'}
    $signature=Get-AuthenticodeSignature -LiteralPath $path
    if($signature.Status -ne 'Valid' -or $signature.SignerCertificate.Subject -notmatch 'Nefarius Software Solutions'){throw '未能验证驱动发布者，操作已取消。'}
}
switch($env:XSP_ACTION) {
    'status' {
        $s=Get-Service -Name ViGEmBus -ErrorAction SilentlyContinue
        if(!$s){'驱动：未发现 ViGEmBus 服务。'}else{"驱动：已安装，服务状态 $($s.Status)。"}
    }
    'download' {
        $tmp=$file+'.'+[guid]::NewGuid().ToString('N')+'.tmp'
        try{
            Invoke-WebRequest -UseBasicParsing 'https://github.com/nefarius/ViGEmBus/releases/download/v1.22.0/ViGEmBus_1.22.0_x64_x86_arm64.exe' -OutFile $tmp
            Verify $tmp
            Move-Item -LiteralPath $tmp -Destination $file -Force
            '下载完成，已验证官方签名及 SHA-256。'
        }finally{if(Test-Path -LiteralPath $tmp){Remove-Item -LiteralPath $tmp}}
    }
    {$_ -in 'install','remove'} {
        Verify $file
        $mode=if($_ -eq 'remove'){'/uninstall'}else{'/install'}
        $r=Start-Process -FilePath $file -Verb RunAs -ArgumentList $mode,'/norestart' -PassThru -Wait
        switch($r.ExitCode){0{'安装程序已结束，请重新检测。'}3010{'操作完成，请重启电脑后重新检测。'}1602{'已取消。'}default{throw "驱动安装程序返回 $($r.ExitCode)，请重新检测。"}}
    }
    default {throw '未知组件操作'}
}
