package pkg
func f(l interface{ Debug(string) }) { l.Debug("hi") }
