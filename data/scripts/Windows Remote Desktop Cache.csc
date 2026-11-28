[Info]
Title=Windows Remote Desktop Cache
Description=Cleans Windows Remote Desktop Connection (mstsc) bitmap cache files.
Risk=Safe

[Files]
File1=DeleteDir|%LocalAppData%\Microsoft\Terminal Server Client\Cache
