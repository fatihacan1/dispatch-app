package main

import (
	"fmt"
	"net"
	"net/http"
	"net/http/httptest"
	"net/url"
	"os"
	"os/exec"
	"path/filepath"
	"reflect"
	"strings"
	"testing"
	"time"
)

func TestIndexArgs(t *testing.T) {
	what, in, terms, err := indexArgs([]string{"search", `open\|close`, "two words", "--in", "src"})
	if err != nil || what != "search" || in != "src" || !reflect.DeepEqual(terms, []string{"open", "close", "two words"}) {
		t.Fatal(what, in, terms, err)
	}
	for _, bad := range [][]string{{}, {"search"}, {"find", "x"}, {"search", "x", "--in"}} {
		if _, _, _, err := indexArgs(bad); err == nil {
			t.Fatal("accepted", bad)
		}
	}
}

func TestIndexConnectionsFindTheNewOneAfterARestart(t *testing.T) {
	dir := t.TempDir()
	old, now := filepath.Join(dir, "connection-a.json"), filepath.Join(dir, "connection-b.json")
	for _, f := range []string{old, now} {
		if err := os.WriteFile(f, []byte("{}"), 0600); err != nil {
			t.Fatal(err)
		}
	}
	_ = os.Chtimes(old, time.Now().Add(-time.Hour), time.Now().Add(-time.Hour))
	if got := indexConnections(filepath.Join(dir, "connection-gone.json")); !reflect.DeepEqual(got, []string{now, old}) {
		t.Fatal(got)
	}
	if got := indexConnections(dir); len(got) != 2 {
		t.Fatal(got)
	}
	if got := indexConnections(""); got != nil {
		t.Fatal(got)
	}
}

// fakeIndex stands in for the app: it writes a connection file and answers with fixed text.
func fakeIndex(t *testing.T, dir, name, token string, seen *url.Values) {
	t.Helper()
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if r.Header.Get("Authorization") != "Bearer "+token {
			w.WriteHeader(401)
			return
		}
		*seen = r.URL.Query()
		_, _ = w.Write([]byte("answer to " + r.URL.Path + "\n"))
	}))
	t.Cleanup(srv.Close)
	u, _ := url.Parse(srv.URL)
	if err := os.WriteFile(filepath.Join(dir, name), []byte(`{"port":`+u.Port()+`,"token":"`+token+`"}`), 0600); err != nil {
		t.Fatal(err)
	}
}

// runCLI runs this test program as if it were `dispatch index …`, so exit codes and output are the real ones.
func runCLI(t *testing.T, dir, info string, args ...string) (string, error) {
	t.Helper()
	cmd := exec.Command(os.Args[0], "-test.run=^TestIndexHelper$")
	cmd.Dir = dir
	cmd.Env = append(os.Environ(), "INDEX_HELPER="+strings.Join(args, "\x1f"), "DISPATCH_INDEX_INFO="+info, "DISPATCH_AGENT=tester")
	out, err := cmd.CombinedOutput()
	return string(out), err
}

func TestIndexHelper(t *testing.T) {
	if v := os.Getenv("INDEX_HELPER"); v != "" {
		wd, _ := os.Getwd()
		runIndex(wd, strings.Split(v, "\x1f"))
		os.Exit(0)
	}
}

func TestIndexSendsEveryTermAndWhoAsks(t *testing.T) {
	dir := t.TempDir()
	var seen url.Values
	fakeIndex(t, dir, "connection-a.json", "k", &seen)
	out, err := runCLI(t, dir, filepath.Join(dir, "connection-a.json"), "search", "a b", "ş&=+", "--in", "src")
	if err != nil || out != "answer to /search\n" {
		t.Fatal(out, err)
	}
	if seen.Get("q") != "a b\nş&=+" || seen.Get("in") != "src" || seen.Get("agent") != "tester" || seen.Get("cwd") == "" {
		t.Fatal(seen)
	}
}

func TestIndexSurvivesARestartACrashAndAWrongKey(t *testing.T) {
	dir := t.TempDir()
	var seen url.Values
	fakeIndex(t, dir, "connection-live.json", "k", &seen)
	past := time.Now().Add(-time.Hour)
	_ = os.Chtimes(filepath.Join(dir, "connection-live.json"), past, past)
	// Newer files left behind by a crash: a closed port, half a file, an empty one.
	for n, c := range map[string]string{"dead": `{"port":1,"token":"x"}`, "half": `{"port":`, "none": ""} {
		_ = os.WriteFile(filepath.Join(dir, "connection-"+n+".json"), []byte(c), 0600)
	}
	for _, info := range []string{filepath.Join(dir, "connection-gone.json"), filepath.Join(dir, "connection-dead.json"), dir} {
		if out, err := runCLI(t, dir, info, "show", "x"); err != nil || out != "answer to /show\n" {
			t.Fatal(info, out, err)
		}
	}
}

// Many files of crashed runs, all newer than the living one, neither hide it nor slow it down.
func TestIndexIsFoundBehindManyDeadConnections(t *testing.T) {
	dir := t.TempDir()
	var seen url.Values
	fakeIndex(t, dir, "connection-alive.json", "k", &seen)
	_ = os.Chtimes(filepath.Join(dir, "connection-alive.json"), time.Now().Add(-time.Hour), time.Now().Add(-time.Hour))
	for i := range 20 {
		l, err := net.Listen("tcp", "127.0.0.1:0")
		if err != nil {
			t.Fatal(err)
		}
		port := l.Addr().(*net.TCPAddr).Port
		_ = l.Close()
		if err := os.WriteFile(filepath.Join(dir, fmt.Sprintf("connection-dead%d.json", i)), []byte(fmt.Sprintf(`{"port":%d,"token":"x"}`, port)), 0600); err != nil {
			t.Fatal(err)
		}
	}
	start := time.Now()
	out, err := askAny(indexConnections(dir), "search", url.Values{"q": {"x"}})
	if err != nil || out != "answer to /search\n" {
		t.Fatal(out, err)
	}
	if d := time.Since(start); d > 400*time.Millisecond {
		t.Fatal("waited for the dead ones:", d)
	}
	// Of two living ones the newer is asked first, also when it is a little slower.
	slow := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, _ *http.Request) {
		time.Sleep(40 * time.Millisecond)
		_, _ = w.Write([]byte("newer"))
	}))
	defer slow.Close()
	u, _ := url.Parse(slow.URL)
	newer := filepath.Join(dir, "connection-newer.json")
	if err := os.WriteFile(newer, []byte(`{"port":`+u.Port()+`,"token":"x"}`), 0600); err != nil {
		t.Fatal(err)
	}
	for range 5 {
		if out, err := askAny([]string{newer, filepath.Join(dir, "connection-alive.json")}, "search", nil); err != nil || out != "newer" {
			t.Fatal(out, err)
		}
	}
	if _, err := askAny(nil, "search", nil); err == nil {
		t.Fatal("no connection must be an error")
	}
}

func TestIndexWaitsForTheAppToStartIt(t *testing.T) {
	dir := t.TempDir()
	var seen url.Values
	go func() {
		time.Sleep(900 * time.Millisecond)
		fakeIndex(t, dir, "connection-late.json", "k", &seen)
	}()
	if out, err := runCLI(t, dir, dir, "outline", "a.go"); err != nil || out != "answer to /outline\n" {
		t.Fatal(out, err)
	}
}

func TestIndexFallsBackToGit(t *testing.T) {
	dir := t.TempDir()
	if err := exec.Command("git", "init", "-q", dir).Run(); err != nil {
		t.Skip("no git")
	}
	_ = os.WriteFile(filepath.Join(dir, "a.txt"), []byte("the blue key "+strings.Repeat("ş", 900)+"\n"), 0600)
	out, err := runCLI(t, dir, "", "search", "blue key", "-e", "missing")
	if err != nil || !strings.Contains(out, "a.txt:1:the blue key") || !strings.Contains(out, "nothing found") || !strings.Contains(out, "did not answer") || len(out) > 1500 {
		t.Fatal(out, err)
	}
	if out, err = runCLI(t, dir, "", "show", "x"); err == nil || !strings.Contains(out, "use grep for now") {
		t.Fatal(out, err)
	}
}
