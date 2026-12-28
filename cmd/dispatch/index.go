package main

import (
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"net/http"
	"net/url"
	"os"
	"os/exec"
	"path/filepath"
	"slices"
	"sort"
	"strings"
	"time"
)

const indexUsage = `usage: dispatch index search <name or text> [more ...] [--in <part of a path>]   where it is defined and used
       dispatch index outline <file> [more ...]                                  what a file defines, with line numbers
       dispatch index show <name> [more ...] [--in <part of a path>]             the code of a function or type`

// indexArgs reads the words after `dispatch index`. A grep-style a|b counts as two terms.
func indexArgs(args []string) (what, in string, terms []string, err error) {
	if len(args) == 0 {
		return "", "", nil, errors.New(indexUsage)
	}
	what = args[0]
	if what != "search" && what != "outline" && what != "show" {
		return "", "", nil, errors.New(indexUsage)
	}
	for i := 1; i < len(args); i++ {
		a := args[i]
		switch {
		case a == "--help" || a == "-h":
			return "", "", nil, errors.New(indexUsage)
		case a == "--in":
			if i+1 >= len(args) {
				return "", "", nil, errors.New("--in needs a part of a path")
			}
			i++
			in = args[i]
		case strings.HasPrefix(a, "--in="):
			in = strings.TrimPrefix(a, "--in=")
		default:
			parts := []string{a}
			if what != "outline" && !strings.ContainsAny(a, "()[]") {
				parts = strings.Split(strings.ReplaceAll(a, `\|`, "|"), "|")
			}
			for _, p := range parts {
				if p = strings.TrimSpace(strings.ReplaceAll(p, "\n", " ")); p != "" {
					terms = append(terms, p)
				}
			}
		}
	}
	if len(terms) == 0 {
		return "", "", nil, errors.New(indexUsage)
	}
	return what, in, terms, nil
}

// indexConnections lists the connection files to try: the one this agent was started with, then the newest ones beside it.
// The app writes a new one each time it starts the index, so an agent that runs longer than that still finds it.
func indexConnections(info string) []string {
	if info == "" {
		return nil
	}
	dir, out := info, []string{}
	if strings.HasSuffix(info, ".json") {
		dir = filepath.Dir(info)
		if _, err := os.Stat(info); err == nil {
			out = append(out, info)
		}
	}
	found, _ := filepath.Glob(filepath.Join(dir, "connection-*.json"))
	age := map[string]time.Time{}
	for _, f := range found {
		if st, err := os.Stat(f); err == nil {
			age[f] = st.ModTime()
		}
	}
	sort.Slice(found, func(i, j int) bool { return age[found[i]].After(age[found[j]]) })
	for _, f := range found {
		if f != info && len(out) < 60 {
			out = append(out, f)
		}
	}
	return out
}

func askIndex(file, what string, q url.Values) (string, error) {
	contents, err := os.ReadFile(file)
	if err != nil {
		return "", err
	}
	var info struct {
		Port  int    `json:"port"`
		Token string `json:"token"`
	}
	if err = json.Unmarshal(contents, &info); err != nil {
		return "", err
	}
	if info.Port < 1 || info.Port > 65535 || info.Token == "" {
		return "", errors.New("invalid workspace index connection")
	}
	req, err := http.NewRequest("GET", fmt.Sprintf("http://127.0.0.1:%d/%s?%s", info.Port, what, q.Encode()), nil)
	if err != nil {
		return "", err
	}
	req.Header.Set("Authorization", "Bearer "+info.Token)
	res, err := (&http.Client{Timeout: 15 * time.Second}).Do(req)
	if err != nil {
		return "", err
	}
	defer res.Body.Close()
	if res.StatusCode != http.StatusOK {
		return "", fmt.Errorf("index returned HTTP %d", res.StatusCode)
	}
	body, err := io.ReadAll(io.LimitReader(res.Body, 256*1024))
	return string(body), err
}

// askAny asks every connection at once. The first in the list that answers wins; one further down waits a moment for those before it.
// A crash leaves its file behind, and on Windows each dead one takes half a second to say no.
func askAny(files []string, what string, q url.Values) (string, error) {
	type reply struct {
		i   int
		out string
		err error
	}
	replies := make(chan reply, len(files))
	for i, f := range files {
		go func() {
			out, err := askIndex(f, what, q)
			replies <- reply{i, out, err}
		}()
	}
	err := errors.New("workspace index is unavailable")
	silent := make([]bool, len(files))
	best := reply{i: len(files)}
	var late <-chan time.Time
	for range files {
		select {
		case r := <-replies:
			if silent[r.i] = r.err != nil; r.err != nil {
				err = r.err
			} else if r.i < best.i {
				best = r
				if late == nil {
					late = time.After(150 * time.Millisecond)
				}
			}
		case <-late:
			return best.out, nil
		}
		if best.i < len(files) && !slices.Contains(silent[:best.i], false) {
			return best.out, nil
		}
	}
	return "", err
}

func runIndex(project string, args []string) {
	what, in, terms, err := indexArgs(args)
	fatal(err)
	cwd, _ := os.Getwd()
	q := url.Values{"q": {strings.Join(terms, "\n")}, "in": {in}, "cwd": {cwd}, "agent": {os.Getenv("DISPATCH_AGENT")}}
	info := os.Getenv("DISPATCH_INDEX_INFO")
	err = errors.New("workspace index is unavailable")
	// The index starts a moment after the app: an agent that is quicker waits for it.
	for try := 0; try < 8 && info != ""; try++ {
		var out string
		if out, err = askAny(indexConnections(info), what, q); err == nil {
			fmt.Print(out)
			return
		}
		time.Sleep(400 * time.Millisecond)
	}
	if what == "search" {
		if out, ok := gitSearch(project, in, terms); ok {
			fmt.Print("(The index did not answer, so this is a plain text search.)\n" + out)
			return
		}
	}
	fatal(fmt.Errorf("%v; use grep for now", err))
}

// gitSearch answers without the index: matching lines from git grep, cut short.
func gitSearch(dir, in string, terms []string) (string, bool) {
	var b strings.Builder
	for _, t := range terms {
		out, err := exec.Command("git", "-C", dir, "grep", "-nIF", "--untracked", "-e", t).Output()
		var exit *exec.ExitError
		if err != nil && !(errors.As(err, &exit) && exit.ExitCode() == 1) {
			return "", false
		}
		fmt.Fprintf(&b, "## %s\n", t)
		n := 0
		for _, l := range strings.Split(strings.TrimSpace(string(out)), "\n") {
			path, _, _ := strings.Cut(l, ":")
			if l == "" || !strings.Contains(strings.ToLower(path), strings.ToLower(filepath.ToSlash(in))) {
				continue
			}
			if n++; n <= 20 {
				if r := []rune(l); len(r) > 240 {
					l = string(r[:240]) + "…"
				}
				b.WriteString(l + "\n")
			}
		}
		if n > 20 {
			fmt.Fprintf(&b, "… %d more lines\n", n-20)
		} else if n == 0 {
			b.WriteString("nothing found\n")
		}
	}
	return b.String(), true
}
