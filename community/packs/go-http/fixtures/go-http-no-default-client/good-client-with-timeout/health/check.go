package health

import (
	"net/http"
	"time"
)

var client = &http.Client{Timeout: 5 * time.Second}

// Alive reports whether the service at url answers in time.
func Alive(url string) bool {
	resp, err := client.Get(url)
	if err != nil {
		return false
	}
	defer resp.Body.Close()
	return resp.StatusCode == http.StatusOK
}
