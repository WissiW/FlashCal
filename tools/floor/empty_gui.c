// Floor of the OS: an empty GUI process reporting how long Windows took to reach main().
#include <windows.h>
#include <stdio.h>
int WINAPI WinMain(HINSTANCE h, HINSTANCE p, LPSTR c, int n) {
    FILETIME cr, ex, k, u, now;
    GetProcessTimes(GetCurrentProcess(), &cr, &ex, &k, &u);
    GetSystemTimePreciseAsFileTime(&now);
    ULONGLONG a = ((ULONGLONG)cr.dwHighDateTime << 32) | cr.dwLowDateTime;
    ULONGLONG b = ((ULONGLONG)now.dwHighDateTime << 32) | now.dwLowDateTime;
    FILE *f = fopen(c, "w");
    if (f) { fprintf(f, "{\"msToMain\": %.1f}", (b - a) / 10000.0); fclose(f); }
    return 0;
}
