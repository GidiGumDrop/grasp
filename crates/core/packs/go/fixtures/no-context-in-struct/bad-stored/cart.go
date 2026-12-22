package shop

import "context"

type Cart struct {
	ctx   context.Context
	Items []string
}
