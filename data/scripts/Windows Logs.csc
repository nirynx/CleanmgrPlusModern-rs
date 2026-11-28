[Info]
Title=Windows Logs
Description=Cleans safe Windows log files (DISM, DPX, SIH, dosvc, NetSetup, Wbem, SetupAPI, SleepStudy, PerfLogs, HTTPERR) without deleting active Windows\Logs folder structure or active CBS.log.
RequiresAdmin=1
Risk=Safe

[Files]
File1=DeleteFile|%SystemDrive%\*.log
File2=DeleteFile|%WinDir%\*.log
File3=DeleteFile|%WinDir%\*.bak
File4=DeleteFile|%WinDir%\Debug\*.log
File5=DeleteFile|%WinDir%\Debug\UserMode\*.log
File6=DeleteFile|%WinDir%\Debug\UserMode\*.bak
File7=DeleteFile|%WinDir%\Logs\DISM\*.log
File8=DeleteFile|%WinDir%\Logs\DPX\*.log
File9=DeleteFile|%WinDir%\Logs\dosvc\*.*|RECURSE
File10=DeleteFile|%WinDir%\Logs\NetSetup\*.*|RECURSE
File11=DeleteFile|%WinDir%\Logs\SIH\*.*|RECURSE
File12=DeleteFile|%WinDir%\Logs\WindowsBackup\*.etl
File13=DeleteFile|%WinDir%\System32\wbem\Logs\*.log
File14=DeleteFile|%WinDir%\System32\wbem\Logs\*.lo_
File15=DeleteFile|%WinDir%\inf\setupapi*.log
File16=DeleteFile|%WinDir%\security\logs\*.log
File17=DeleteFile|%WinDir%\security\logs\*.old
File18=DeleteFile|%WinDir%\System32\LogFiles\HTTPERR\*.*
File19=DeleteFile|%WinDir%\System32\LogFiles\WMI\*.*|RECURSE
File20=DeleteFile|%WinDir%\System32\SleepStudy\*.etl
File21=DeleteFile|%WinDir%\System32\SleepStudy\ScreenOn\*.etl
File22=DeleteFile|%AllUsersProfile%\USOShared\Logs\*.*|RECURSE
File23=DeleteFile|%AllUsersProfile%\Microsoft\Windows Security Health\Logs\*.*|RECURSE
File24=DeleteFile|%SystemDrive%\PerfLogs\System\Diagnostics\*.*|RECURSE
File25=DeleteFile|%SystemDrive%\PerfLogs\System\Performance\*.*|RECURSE
File26=DeleteFile|%LocalAppData%\Microsoft\Windows\WindowsUpdate.log
File27=DeleteFile|%LocalAppData%\Diagnostics\*.*|RECURSE
