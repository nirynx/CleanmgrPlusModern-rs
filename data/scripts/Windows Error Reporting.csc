[Info]
Title=Windows Error Reporting
Description=Cleans Windows Error Reporting logs, systemprofile CrashDumps, and WER ReportQueue.
RequiresAdmin=1
Risk=Safe

[Files]
File1=Detect|HKCU\Software\Microsoft\Windows\Windows Error Reporting
File2=DeleteFile|%WinDir%\System32\config\systemprofile\AppData\Local\CrashDumps\*.dmp
File3=DeleteFile|%WinDir%\SysWOW64\config\systemprofile\AppData\Local\CrashDumps\*.dmp
File4=DeleteDir|%AllUsersProfile%\Microsoft\Windows\WER\ReportQueue
File5=DeleteDir|%AllUsersProfile%\Microsoft\Windows\WER\Temp
