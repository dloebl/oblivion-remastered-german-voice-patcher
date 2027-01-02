@echo off
setlocal enabledelayedexpansion

set "CONFIG_FILE=%~dp0..\..\..\config\settings.txt"

:manager
cls
if exist "%CONFIG_FILE%" (
    for /f "usebackq tokens=1,* delims==" %%A in ("%CONFIG_FILE%") do (
        if not "%%A"=="" if not "%%A:~0,1"==";" (
            set "key=%%A"
            set "value=%%B"

            if "!value:~-1!"==" " (
                set "value=!value:~0,-1!"
            )

            set "!key!=!value!"
        )
    )

    if not defined LANGUAGE (
        call :prompt_language
    )

    if /i "!LANGUAGE!"=="english" set "LANGUAGE=original"
    if /i "!LANGUAGE!"=="en" set "LANGUAGE=original"
    if /i "!LANGUAGE!"=="classic" set "LANGUAGE=original"

    if /i not "!LANGUAGE!"=="original" (
        if not exist "!DIRECTORY_ORIGINAL!\Oblivion - Voices1.bsa" (
            call :check_path "!DIRECTORY_ORIGINAL!" "Oblivion - Voices1.bsa" "Original Oblivion" "eingabe_original"
        )
    )

    if not exist "!DIRECTORY_OBRE!\Dev\ObvData\Data\Oblivion - Voices1.bsa" (
        call :check_path "!DIRECTORY_OBRE!" "Dev\ObvData\Data\Oblivion - Voices1.bsa" "Oblivion Remastered" "eingabe_obre"
    )

    if defined DIRECTORY_BACKUP (
        if not exist "!DIRECTORY_BACKUP!\" (
            call :check_path "!DIRECTORY_BACKUP!" "" "backup directory" "eingabe_backup"
        )
    ) else (
        call :check_path "!DIRECTORY_BACKUP!" "" "backup directory" "eingabe_backup"
    )

    if not defined REMOVE_TEMP_FILES (
        call :prompt_flag "Remove temporary files after successfully creating the mod" "REMOVE_TEMP_FILES"
    )

    if not defined IGNORE_MISMATCH (
        echo IGNORE_MISMATCH=false>> "%CONFIG_FILE%"
    )
) else (
    goto eingabe_obre
)

exit /b

:check_path
set "PATH_VALUE=%~1"
set "TEST_FILE=%~2"
set "DESC=%~3"
set "RETRY_FUNC=%~4"

if not "!PATH_VALUE!"=="" (
	if "%TEST_FILE%" == "" (
		if not exist "!PATH_VALUE!" (
			echo ERROR: Could not find %DESC% with the given path! Please enter a new path.

			findstr /v /r "^%VAR_NAME%=.*" "%CONFIG_FILE%" > "%CONFIG_FILE%.tmp"
			move /y "%CONFIG_FILE%.tmp" "%CONFIG_FILE%" >nul

			pause
			goto %RETRY_FUNC%
		)
	) else (
		if not exist "!PATH_VALUE!\%TEST_FILE%" (
			echo ERROR: Could not find %DESC% with the given path! Please enter a new path.

			findstr /v /r "^%VAR_NAME%=.*" "%CONFIG_FILE%" > "%CONFIG_FILE%.tmp"
			move /y "%CONFIG_FILE%.tmp" "%CONFIG_FILE%" >nul

			pause
			goto %RETRY_FUNC%
		)
	)
) else (
    goto %RETRY_FUNC%
)

goto manager

:eingabe_original
cls
call :prompt_path "Please enter the path to Original Oblivion" "Oblivion - Voices1.bsa" "DIRECTORY_ORIGINAL" "Example path: '...\Steam\SteamApps\common\Oblivion\Data'"
goto manager

:eingabe_obre
cls
call :prompt_path "Please enter the path to Oblivion Remastered" "Dev\ObvData\Data\Oblivion - Voices1.bsa" "DIRECTORY_OBRE" "Example path: '...\Steam\SteamApps\common\Oblivion Remastered\OblivionRemastered\Content'"
goto manager

:eingabe_backup
cls
call :prompt_path "Please choose a folder for us to backup files in" "" "DIRECTORY_BACKUP" "This directory is used to save the original version of files we have to modify"
goto manager


:prompt_path
set "DESC=%~1"
set "REQUIRED_FILE=%~2"
set "VAR_NAME=%~3"
set "EXAMPLE=%~4"

echo %DESC%:

if not "%EXAMPLE%" == "" (
    echo Example path: '...\%EXAMPLE%'
)

:prompt_path_loop
set /p "selectedPath="
set selectedPath=!selectedPath:"=!

if exist "!selectedPath!\%REQUIRED_FILE%" (
	if exist "%CONFIG_FILE%" (
		findstr /v /r "^%VAR_NAME%=.*" "%CONFIG_FILE%" > "%CONFIG_FILE%.tmp"
		move /y "%CONFIG_FILE%.tmp" "%CONFIG_FILE%" >nul
	)

    echo %VAR_NAME%=!selectedPath!>> "%CONFIG_FILE%"
    goto manager
) else (
    echo ERROR: Wrong folder selected, please try again.
    goto prompt_path_loop
)

exit /b

:prompt_language
echo Select voice language:
echo   [1] German (default, requires original German Oblivion)
echo   [2] French (requires original French Oblivion)
echo   [3] Original (2006 English Voices - no original Oblivion required)

:prompt_language_loop
set "langAnswer="
set "selectedLang="
set /p "langAnswer=Choose language [1/2/3, Enter for German]: "
if defined langAnswer set "langAnswer=!langAnswer:"=!"

if not defined langAnswer set "selectedLang=german"
if "!langAnswer!"=="1" set "selectedLang=german"
if /i "!langAnswer!"=="german" set "selectedLang=german"
if /i "!langAnswer!"=="de" set "selectedLang=german"
if "!langAnswer!"=="2" set "selectedLang=french"
if /i "!langAnswer!"=="french" set "selectedLang=french"
if /i "!langAnswer!"=="fr" set "selectedLang=french"
if "!langAnswer!"=="3" set "selectedLang=original"
if /i "!langAnswer!"=="original" set "selectedLang=original"
if /i "!langAnswer!"=="english" set "selectedLang=original"
if /i "!langAnswer!"=="en" set "selectedLang=original"
if /i "!langAnswer!"=="classic" set "selectedLang=original"

if defined selectedLang (
    if exist "%CONFIG_FILE%" (
        findstr /v /r "^LANGUAGE=.*" "%CONFIG_FILE%" > "%CONFIG_FILE%.tmp"
        move /y "%CONFIG_FILE%.tmp" "%CONFIG_FILE%" >nul
    )
    echo LANGUAGE=!selectedLang!>> "%CONFIG_FILE%"
    set "selectedLang="
    goto manager
) else (
    echo ERROR: Invalid selection, please enter 1, 2, or 3.
    goto prompt_language_loop
)

exit /b

:prompt_flag
set "DESC=%~1"
set "VAR_NAME=%~2"

echo %DESC%:

:prompt_flag_loop
set /p "answer=Do you want to enable this settings? [y/n]"
set answer=!answer:"=!

if "!answer!"=="y" (
    if exist "%CONFIG_FILE%" (
		findstr /v /r "^%VAR_NAME%=.*" "%CONFIG_FILE%" > "%CONFIG_FILE%.tmp"
		move /y "%CONFIG_FILE%.tmp" "%CONFIG_FILE%" >nul
	)

    echo %VAR_NAME%=true>> "%CONFIG_FILE%"
    goto manager
) else (
	if "!answer!"=="n" (
        if exist "%CONFIG_FILE%" (
            findstr /v /r "^%VAR_NAME%=.*" "%CONFIG_FILE%" > "%CONFIG_FILE%.tmp"
            move /y "%CONFIG_FILE%.tmp" "%CONFIG_FILE%" >nul
        )

        echo %VAR_NAME%=false>> "%CONFIG_FILE%"
        goto manager
	) else (
		goto prompt_flag_loop
	)
)

exit /b
