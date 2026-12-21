package helium

import (
	"bytes"
	"encoding/json"
	"fmt"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
)

// Client is a thin, zero-dependency Go wrapper around the `helium` CLI binary.
// All commands execute directly via argv (never through a host shell).
type Client struct {
	Binary  string
	Workdir string
}

// CommandResult captures output and parsed summary fields from a CLI invocation.
type CommandResult struct {
	Stdout string
	Stderr string
	RunID  string
	Status string
}

// RunOptions configures optional flags for `helium run` and `helium resume`.
type RunOptions struct {
	Vars         map[string]string
	Profiles     string
	AgentAdapter string
	AgentCmd     string
}

// ReviewOptions configures optional flags for `helium review approve|reject`.
type ReviewOptions struct {
	Comment      string
	Resume       bool
	Profiles     string
	AgentAdapter string
	AgentCmd     string
}

// NewClient constructs a Helium CLI client with sensible defaults.
func NewClient(binary, workdir string) *Client {
	if strings.TrimSpace(binary) == "" {
		binary = "helium"
	}
	if strings.TrimSpace(workdir) == "" {
		workdir = "."
	}
	return &Client{Binary: binary, Workdir: workdir}
}

func (c *Client) exec(args ...string) (*CommandResult, error) {
	cmd := exec.Command(c.Binary, args...)
	var stdout, stderr bytes.Buffer
	cmd.Stdout = &stdout
	cmd.Stderr = &stderr
	err := cmd.Run()
	res := parseCommandResult(stdout.String(), stderr.String())
	if err != nil {
		return res, fmt.Errorf("helium %s failed: %w (%s)", strings.Join(args, " "), err, strings.TrimSpace(res.Stderr))
	}
	return res, nil
}

func (c *Client) Validate(workflow string) (*CommandResult, error) {
	return c.exec("validate", workflow)
}

func (c *Client) Run(workflow string, opts RunOptions) (*CommandResult, error) {
	args := []string{"run", workflow, "--workdir", c.Workdir}
	args = appendRunOpts(args, opts)
	return c.exec(args...)
}

func (c *Client) Resume(runID string, opts RunOptions) (*CommandResult, error) {
	args := []string{"resume", runID, "--workdir", c.Workdir}
	args = appendRunOpts(args, opts)
	return c.exec(args...)
}

func (c *Client) Runs() (*CommandResult, error) {
	return c.exec("runs", "--workdir", c.Workdir)
}

func (c *Client) Status(runID string) (*CommandResult, error) {
	return c.exec("status", runID, "--workdir", c.Workdir)
}

func (c *Client) ReadStateJSON(runID string, out any) error {
	path := filepath.Join(c.Workdir, ".helium", "runs", runID, "state.json")
	raw, err := os.ReadFile(path)
	if err != nil {
		return err
	}
	return json.Unmarshal(raw, out)
}

func (c *Client) ReviewShow(runID string) (string, error) {
	res, err := c.exec("review", "show", runID, "--workdir", c.Workdir)
	if err != nil {
		return "", err
	}
	return res.Stdout, nil
}

func (c *Client) ReviewApprove(runID string, opts ReviewOptions) (*CommandResult, error) {
	args := []string{"review", "approve", runID, "--workdir", c.Workdir}
	if opts.Comment != "" {
		args = append(args, "--comment", opts.Comment)
	}
	args = appendReviewOpts(args, opts)
	return c.exec(args...)
}

func (c *Client) ReviewReject(runID, comment string, opts ReviewOptions) (*CommandResult, error) {
	args := []string{"review", "reject", runID, "--comment", comment, "--workdir", c.Workdir}
	args = appendReviewOpts(args, opts)
	return c.exec(args...)
}

func (c *Client) ReviewAbort(runID, reason string) (*CommandResult, error) {
	args := []string{"review", "abort", runID, "--workdir", c.Workdir}
	if reason != "" {
		args = append(args, "--reason", reason)
	}
	return c.exec(args...)
}

func (c *Client) Inspect(runID string) (*CommandResult, error) {
	return c.exec("inspect", runID, "--workdir", c.Workdir)
}

func appendRunOpts(args []string, opts RunOptions) []string {
	for k, v := range opts.Vars {
		args = append(args, "--var", fmt.Sprintf("%s=%s", k, v))
	}
	if opts.Profiles != "" {
		args = append(args, "--profiles", opts.Profiles)
	}
	if opts.AgentAdapter != "" {
		args = append(args, "--agent-adapter", opts.AgentAdapter)
	}
	if opts.AgentCmd != "" {
		args = append(args, "--agent-cmd", opts.AgentCmd)
	}
	return args
}

func appendReviewOpts(args []string, opts ReviewOptions) []string {
	if opts.Resume {
		args = append(args, "--resume")
	}
	if opts.Profiles != "" {
		args = append(args, "--profiles", opts.Profiles)
	}
	if opts.AgentAdapter != "" {
		args = append(args, "--agent-adapter", opts.AgentAdapter)
	}
	if opts.AgentCmd != "" {
		args = append(args, "--agent-cmd", opts.AgentCmd)
	}
	return args
}

func parseCommandResult(stdout, stderr string) *CommandResult {
	res := &CommandResult{Stdout: stdout, Stderr: stderr}
	for _, line := range strings.Split(stdout, "\n") {
		trimmed := strings.TrimSpace(line)
		if strings.HasPrefix(trimmed, "Run ID:") {
			res.RunID = strings.TrimSpace(strings.TrimPrefix(trimmed, "Run ID:"))
		} else if strings.HasPrefix(trimmed, "Status:") {
			res.Status = strings.TrimSpace(strings.TrimPrefix(trimmed, "Status:"))
		}
	}
	return res
}
