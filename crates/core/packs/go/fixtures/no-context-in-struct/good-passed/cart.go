package shop

import "context"

type Cart struct{ Items []string }

func (c *Cart) Save(ctx context.Context) error { return nil }
