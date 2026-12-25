package shop

import "testing"

type accessor[T any] struct{ get func() T }

func (a accessor[T]) run(t *testing.T) {
	t.Run("get", func(t *testing.T) {
		if a.get == nil {
			t.Fatal("nothing to get")
		}
	})
}

var total = accessor[int]{get: func() int { return 1 }}

func TestTotal(t *testing.T) {
	total.run(t)
}

func TestMain(m *testing.M) {
	m.Run()
}
