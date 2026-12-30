package main

import (
	"bytes"
	"encoding/binary"
	"errors"
	"fmt"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"syscall"
	"time"
	"unicode/utf16"
)

type environment struct {
	Prefix   string
	Wine     string
	Settings map[string]string
}

// Wine also exports process-local socket descriptors and loader state. Only
// forward settings that can be shared by a second Windows application.
func shared(key string) bool {
	switch key {
	case "WINESERVER", "WINEDLLPATH", "WINEDLLOVERRIDES", "WINEESYNC", "WINEFSYNC",
		"WINENTSYNC", "WINEARCH", "DXVK_CONFIG_FILE", "DXVK_FILTER_DEVICE_NAME",
		"VK_ICD_FILENAMES", "VK_DRIVER_FILES", "DRI_PRIME", "__NV_PRIME_RENDER_OFFLOAD",
		"__GLX_VENDOR_LIBRARY_NAME":
		return true
	}
	return false
}

func exists(path string) bool {
	s, err := os.Stat(path)
	return err == nil && s.Mode().IsRegular()
}

func wineProgram(loader string) string {
	dir := filepath.Dir(loader)
	if strings.HasSuffix(dir, "-unix") && filepath.Base(filepath.Dir(dir)) == "wine" {
		dir = filepath.Join(dir, "../../../bin")
	}
	for _, name := range []string{"wine", "wine64"} {
		if program, err := exec.LookPath(filepath.Join(dir, name)); err == nil {
			return program
		}
	}
	return ""
}

var noSession = errors.New("Open Battle.net as usual, leave it running, then try again.")
var managed = errors.New("Battle.net is running through Steam or a sandboxed app. Use its Run EXE option to open the Windows installer in the same environment.")

func sameFile(a, b string) bool {
	x, err := os.Stat(a)
	y, err2 := os.Stat(b)
	return err == nil && err2 == nil && os.SameFile(x, y)
}

// Only read the environment of Battle.net processes owned by this user.
// Compare both files through the process root before trusting container paths.
func discover(proc string) (environment, error) {
	var found environment
	processes, _ := filepath.Glob(filepath.Join(proc, "[0-9]*"))
	for _, p := range processes {
		info, err := os.Stat(p)
		if err != nil || info.Sys().(*syscall.Stat_t).Uid != uint32(os.Getuid()) {
			continue
		}
		name, err := os.ReadFile(filepath.Join(p, "comm"))
		if err != nil || !strings.EqualFold(strings.TrimSpace(string(name)), "battle.net.exe") {
			continue
		}
		loader, err := os.Readlink(filepath.Join(p, "exe"))
		if err != nil || !filepath.IsAbs(loader) {
			continue
		}
		switch filepath.Base(loader) {
		case "wine", "wine64", "wine-preloader", "wine64-preloader":
		default:
			continue
		}
		data, err := os.ReadFile(filepath.Join(p, "environ"))
		if err != nil {
			continue
		}
		env := environment{Settings: map[string]string{}}
		home, _ := os.UserHomeDir()
		for _, entry := range bytes.Split(data, []byte{0}) {
			key, value, _ := strings.Cut(string(entry), "=")
			switch key {
			case "FLATPAK_ID", "STEAM_COMPAT_DATA_PATH", "SteamAppId":
				if value != "" {
					return environment{}, managed
				}
			case "HOME":
				home = value
			case "WINEPREFIX":
				env.Prefix = value
			default:
				if shared(key) {
					env.Settings[key] = value
				}
			}
		}
		if env.Prefix == "" {
			env.Prefix = filepath.Join(home, ".wine")
		}
		if !filepath.IsAbs(env.Prefix) || exists(filepath.Join(p, "root/.flatpak-info")) ||
			!sameFile(env.Prefix, filepath.Join(p, "root", env.Prefix)) || !sameFile(loader, filepath.Join(p, "exe")) {
			return environment{}, managed
		}
		env.Wine = wineProgram(loader)
		if err := env.validate(); err != nil {
			return environment{}, err
		}
		if found.Prefix != "" && (!sameFile(found.Prefix, env.Prefix) || !sameFile(found.Wine, env.Wine)) {
			return environment{}, errors.New("Multiple Battle.net installations are open. Leave only the one you use for StarCraft running, then try again.")
		}
		found = env
	}
	if found.Prefix == "" {
		return environment{}, noSession
	}
	return found, nil
}

func (e environment) validate() error {
	if !filepath.IsAbs(e.Wine) || syscall.Access(e.Wine, 1) != nil || !exists(e.Wine) {
		return errors.New("The Wine runner is missing. Open Battle.net and run PsiLink setup again.")
	}
	drive, err := os.Stat(filepath.Join(e.Prefix, "drive_c"))
	registry, regErr := os.Open(filepath.Join(e.Prefix, "system.reg"))
	if regErr != nil {
		return fmt.Errorf("Cannot find the Battle.net environment in %s.", e.Prefix)
	}
	defer registry.Close()
	if !filepath.IsAbs(e.Prefix) || err != nil || !drive.IsDir() {
		return errors.New("Missing Wine drive. Run setup with Battle.net open.")
	}
	var header [1024]byte
	n, err := registry.Read(header[:])
	if err != nil || !bytes.Contains(header[:n], []byte("#arch=win64")) {
		return errors.New("PsiLink needs a 64-bit Wine environment.")
	}
	return nil
}

func (e environment) command(args ...string) *exec.Cmd {
	cmd := exec.Command(e.Wine, args...)
	cmd.Env = append(os.Environ(), "WINEPREFIX="+e.Prefix)
	for k, v := range e.Settings {
		if shared(k) {
			cmd.Env = append(cmd.Env, k+"="+v)
		}
	}
	// Wine's automatic shortcut calls the system wine executable, which can
	// open the prefix with the wrong runner. Use the saved launcher instead.
	overrides, ok := e.Settings["WINEDLLOVERRIDES"]
	if !ok {
		overrides = os.Getenv("WINEDLLOVERRIDES")
	}
	if !strings.Contains(strings.ToLower(overrides), "winemenubuilder") {
		if overrides != "" {
			overrides += ";"
		}
		cmd.Env = append(cmd.Env, "WINEDLLOVERRIDES="+overrides+"winemenubuilder.exe=")
	}
	cmd.Stderr = os.Stderr
	return cmd
}

func (e environment) installedPath() (string, error) {
	// The Windows user name can differ from the Linux login. Use Unicode and
	// keep user-controlled paths out of cmd's command language.
	cmd := e.command("cmd.exe", "/d", "/u", "/c", "set LOCALAPPDATA")
	cmd.WaitDelay = 3 * time.Second
	out, err := cmd.Output()
	if err != nil {
		return "", fmt.Errorf("Could not read the Wine profile: %w", err)
	}
	units := make([]uint16, len(out)/2)
	for i := range units {
		units[i] = binary.LittleEndian.Uint16(out[2*i:])
	}
	for _, line := range strings.Split(string(utf16.Decode(units)), "\n") {
		name, value, _ := strings.Cut(strings.TrimSuffix(line, "\r"), "=")
		if !strings.EqualFold(name, "LOCALAPPDATA") || len(value) < 3 || value[1:3] != `:\` {
			continue
		}
		// Upgrades keep the original directory so saved shortcuts keep working.
		for _, rel := range []string{`PsiLink\PsiLink.exe`, `Unspire\PsiLink.exe`, `Unspire\Unspire.exe`} {
			exe := value + `\Programs\` + rel
			path := filepath.Join(e.Prefix, "dosdevices", strings.ToLower(exe[:2]), strings.ReplaceAll(exe[3:], `\`, "/"))
			if exists(path) {
				return exe, nil
			}
		}
	}
	return "", errors.New("PsiLink was not found in this Wine profile. Open Battle.net and run setup again.")
}
