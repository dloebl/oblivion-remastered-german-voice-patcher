@echo off
chcp 65001 >nul
setlocal enabledelayedexpansion

cd /d "%~dp0"

call "%~dp0tools\scripts\batch\get-settings.bat"
cls

set "VERSION_FILE=%~dp0config\version.txt"
if not exist "%VERSION_FILE%" (
    echo ERROR: Version file not found at %VERSION_FILE%
    pause
    exit /b 1
)
set /p VERSION=<"%VERSION_FILE%"

echo =======================================================================================
echo ===                                                                                 ===
echo ===                Oblivion Remastered German Voice Patcher !VERSION!                  ===
echo ===                                                                                 ===
echo =======================================================================================
echo === Nexusmods: https://www.nexusmods.com/oblivionremastered/mods/1092               ===
echo === Github:    https://github.com/dloebl/oblivion-remastered-german-voice-patcher   ===
echo === Discord:   https://discord.gg/CTsmFfj5                                          ===
echo =======================================================================================
echo.

set "CONFIG_FILE=%~dp0config\settings.txt"
if exist "%CONFIG_FILE%" (
    for /f "usebackq tokens=1,* delims==" %%A in ("%CONFIG_FILE%") do (
        if not "%%A"=="" if not "%%A:~0,1"==";" (
            set "key=%%A"
            set "value=%%B"
            if "!value:~-1!"==" " set "value=!value:~0,-1!"
            set "!key!=!value!"
        )
    )
) else (
    echo ERROR: No settings file found at %CONFIG_FILE%
    pause
    exit /b 1
)

if not defined LANGUAGE set "LANGUAGE=german"
if /i "!LANGUAGE!"=="english" set "LANGUAGE=original"
if /i "!LANGUAGE!"=="en" set "LANGUAGE=original"
if /i "!LANGUAGE!"=="classic" set "LANGUAGE=original"

set "RESULT_FOLDER=Mod\Content"
set "VOICES_1=Oblivion - Voices1"
set "VOICES_2=Oblivion - Voices2"
set "SHIVERING_ISLES=DLCShiveringIsles - Voices"
set "KNIGHTS=Knights"
set "DLC_1=DLCHorseArmor"
set "DLC_2=DLCOrrery"
set "DLC_3=DLCThievesDen"
set "DLC_4=DLCVilelair"

echo STEP: Building mod
echo.
"%~dp0tools\voxmeld\patcher.exe" -root "%~dp0." -phase all -out "%~dp0Mod"
if errorlevel 1 (
    echo.
    echo ERROR: Patcher failed. See output above.
    pause
    exit /b 1
)

echo.
echo STEP: Verifying generated .pak references...
"%~dp0tools\voxmeld\patcher.exe" -root "%~dp0." -phase verify -pak "%~dp0Mod\Content\Paks\~mods\!LANGUAGE!-voices-oblivion-remastered-voxmeld_!VERSION!_P.pak"
if errorlevel 1 (
    echo.
    echo ERROR: Verification failed. See output above.
    pause
    exit /b 1
)

echo.
echo INFO: Mod creation and verification were successful!
echo.
call "%~dp0tools\scripts\batch\install-mod.bat"
echo.
pause
