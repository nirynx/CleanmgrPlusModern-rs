[Info]
Title=Windows Update Logs
Description=Cleans Windows Update ETL trace logs in %WinDir%\Logs\WindowsUpdate.
RequiresAdmin=1
Risk=Safe

[Files]
File1=Detect|%WinDir%\Logs\WindowsUpdate
File2=DeleteDir|%WinDir%\Logs\WindowsUpdate\*.*
