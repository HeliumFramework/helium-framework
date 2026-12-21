# Helium Go SDK

Thin, zero-dependency Go wrapper around the Helium Rust CLI (`helium`) and the `helium.agent/v1alpha1` protocol.

## Quickstart

```go
package main

import (
	"fmt"
	helium "github.com/helium-framework/helium-sdk-go"
)

func main() {
	client := helium.NewClient("helium", ".")
	if _, err := client.Validate("docs/examples/phase1-deterministic-demo.yaml"); err != nil {
		panic(err)
	}
	res, err := client.Run("docs/examples/phase1-deterministic-demo.yaml", helium.RunOptions{})
	if err != nil {
		panic(err)
	}
	fmt.Println("Run ID:", res.RunID, "Status:", res.Status)
}
```
