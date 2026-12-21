package helium

import (
	"encoding/json"
	"io"
	"os"
)

const AgentProtocolVersion = "helium.agent/v1alpha1"

type AgentUsage struct {
	Turns        *int `json:"turns,omitempty"`
	InputTokens  *int `json:"input_tokens,omitempty"`
	OutputTokens *int `json:"output_tokens,omitempty"`
	TotalTokens  *int `json:"total_tokens,omitempty"`
}

type AgentResponse struct {
	Status   string            `json:"status"`
	Summary  string            `json:"summary,omitempty"`
	Findings []string          `json:"findings,omitempty"`
	Outputs  map[string]string `json:"outputs,omitempty"`
	Usage    *AgentUsage       `json:"usage,omitempty"`
}

type SensorReport struct {
	Status   string   `json:"status"`
	Summary  string   `json:"summary"`
	Findings []string `json:"findings"`
}

// ServeAgentAdapter reads one helium.agent/v1alpha1 JSON payload from stdin,
// invokes handler, and writes the JSON response to stdout.
func ServeAgentAdapter(handler func(request map[string]any) (AgentResponse, error)) error {
	raw, err := io.ReadAll(os.Stdin)
	if err != nil {
		return err
	}
	var req map[string]any
	if err := json.Unmarshal(raw, &req); err != nil {
		return err
	}
	resp, err := handler(req)
	if err != nil {
		return err
	}
	enc := json.NewEncoder(os.Stdout)
	return enc.Encode(resp)
}

// WriteSensorReport emits a structured Helium sensor report to stdout.
func WriteSensorReport(passed bool, summary string, findings []string) error {
	status := "fail"
	if passed {
		status = "pass"
	}
	if findings == nil {
		findings = []string{}
	}
	return json.NewEncoder(os.Stdout).Encode(SensorReport{
		Status:   status,
		Summary:  summary,
		Findings: findings,
	})
}
