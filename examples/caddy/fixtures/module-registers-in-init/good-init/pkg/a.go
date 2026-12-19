package pkg
import "caddy"
type M struct{}
func init() { caddy.RegisterModule(M{}) }
func (M) CaddyModule() int { return 0 }
