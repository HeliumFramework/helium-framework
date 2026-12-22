# SDK Go do Helium

Wrapper fino em Go, sem dependências externas, para a CLI em Rust do Helium (`helium`) e para o protocolo `helium.agent/v1alpha1`.

## Início Rápido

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
