#include "el_body.h"
#include "document.h"

litehtml::el_body::el_body(const std::shared_ptr<litehtml::document>& doc) : litehtml::html_tag(doc)
{
}

// Better Mail: keep bgcolor at attribute priority so a stylesheet can override it.
void litehtml::el_body::parse_attributes()
{
	if(const char* color = get_attr("bgcolor"))
		m_style.add_property(_background_color_, color, "", false, get_document()->container());
	html_tag::parse_attributes();
}

bool litehtml::el_body::is_body()  const
{
	return true;
}
